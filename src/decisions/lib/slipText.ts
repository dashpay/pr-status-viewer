// Words for why an epic slipped: core's own labels (`SlipLevel::label` and
// `SlipLevel::sentence`) and plain sentences for what the backend's `EpicSlip`
// says. Pure. Nothing here decides a rule: the level, the causes and their
// order, who waits on whom and every event all come from the backend.

import type { Party, SlipCause, SlipDecision, SlipEvent, SlipExpectation, SlipLevel, SlipWait } from "../types";
import { dayText, partyTextFor } from "./expectationText";
import { sameLogin } from "./text";

/** Core's `SlipLevel::label`: the words on the pill. */
export const SLIP_LEVEL_LABEL: Record<SlipLevel, string> = {
  late: "Late",
  atRisk: "At risk",
  metLate: "Met late",
  onTrack: "On track",
  noDates: "No dates",
};

/** Core's `SlipLevel::sentence`: what the level means. */
export const SLIP_LEVEL_SENTENCE: Record<SlipLevel, string> = {
  late: "Something tied to it is late or was not met.",
  atRisk: "Something it depends on is in trouble.",
  metLate: "Something tied to it slipped, and was met or answered late.",
  onTrack: "Nothing tied to it is late or at risk.",
  noDates: "No expectation with a date is tied to it.",
};

const days = (n: number) => `${n} ${n === 1 ? "day" : "days"}`;

/** A login, or "you" for the viewer. */
export function whoText(login: string, me: string | null): string {
  return sameLogin(login, me) ? "you" : login;
}

/** The same, at the start of a sentence. */
function Who(login: string, me: string | null): string {
  const text = whoText(login, me);
  return text === "you" ? "You" : text;
}

/** A time as the day it fell on, as people write it: `5 Jan 2027`. */
export function onDayText(time: string): string {
  return dayText(time.slice(0, 10));
}

/**
 * Who waited on whom along a cause's chain, from the expectation tied to the
 * epic down to where it slipped: "sam waited on bruno, who waited on berenice,
 * who waited on petra." An id the lookup does not hold ends the sentence.
 */
export function chainText(chain: readonly string[], lookup: ReadonlyMap<string, SlipExpectation>, me: string | null): string | null {
  const steps = chain.map((id) => lookup.get(id)).filter((e): e is SlipExpectation => e != null);
  if (steps.length === 0) return null;
  const of = (party: Party) => partyTextFor(party, me);
  const parts = [`${Who(steps[0].expectedBy, me)} waited on ${of(steps[0].expectedOf)}`];
  for (const step of steps.slice(1)) parts.push(`who waited on ${of(step.expectedOf)}`);
  return `${parts.join(", ")}.`;
}

/** How a cause stands, in words: "Met late, 5 days late", "Late, 2 days late". */
export function causeFacts(cause: SlipCause, lookup: ReadonlyMap<string, SlipExpectation>, decisions: ReadonlyMap<string, SlipDecision>): string[] {
  if (cause.kind === "expectation") {
    const e = lookup.get(cause.expectation);
    if (!e) return [];
    const facts = [`Due ${dayText(e.due)}`];
    if (e.firstDue !== e.due) facts.push(`first asked for ${dayText(e.firstDue)}`);
    if (e.daysLate != null && e.daysLate > 0) facts.push(`${days(e.daysLate)} late`);
    return facts;
  }
  const d = decisions.get(cause.decision);
  if (!d) return [];
  const facts: string[] = [];
  if (d.neededBy) facts.push(`Needed by ${onDayText(d.neededBy)}`);
  if (d.decidedAt) facts.push(`decided ${onDayText(d.decidedAt)}`);
  else if (d.open) facts.push("not decided yet");
  if (d.daysLate != null) facts.push(`${days(d.daysLate)} late`);
  return facts;
}

/** Why a decision is among the causes, in words. */
export function decisionWhyText(d: SlipDecision): string {
  const parts: string[] = [];
  if (d.namedBy.length > 0) parts.push(`Named as a cause on ${d.namedBy.join(", ")}.`);
  if (d.daysLate != null) {
    parts.push(d.decidedAt ? `Decided ${days(d.daysLate)} after it was needed.` : `Open ${days(d.daysLate)} past the day it was needed by.`);
  }
  if (d.inTheWay) parts.push("Still in its way.");
  return parts.join(" ");
}

/** One wait, in words: "bruno waits on ana's answer", "sam to decide". */
export function waitText(wait: SlipWait, me: string | null): string {
  const on = whoText(wait.on, me);
  const answer = on === "you" ? "your answer" : `${on}'s answer`;
  if (wait.about.kind === "decision") return on === "you" ? "Waits on you to decide" : `Waits on ${on} to decide`;
  if (!wait.by) return `Waits on ${answer}`;
  const by = Who(wait.by, me);
  return `${by} ${by === "You" ? "wait" : "waits"} on ${answer}`;
}

/** The id a wait is about. */
export function waitSubject(wait: SlipWait): string {
  switch (wait.about.kind) {
    case "expectation":
      return wait.about.expectation;
    case "question":
      return wait.about.question;
    case "decision":
      return wait.about.decision;
    default:
      return `${wait.about.repo}#${wait.about.number}`;
  }
}

/** What an event is about: an expectation's or a decision's id. */
export function eventSubject(event: SlipEvent): string {
  return "expectation" in event ? event.expectation : event.decision;
}

/** One event as a sentence, without what was written (the reason, the note), which is shown apart. */
export function eventText(event: SlipEvent, me: string | null): string {
  switch (event.kind) {
    case "dateMoved": {
      const how = event.days === 0 ? "" : event.days > 0 ? `, ${days(event.days)} later` : `, ${days(-event.days)} earlier`;
      const when = event.agreed ? "after it was agreed" : "before it was agreed";
      const who = event.offeredBy
        ? `${Who(event.offeredBy, me)} offered it and ${whoText(event.by, me)} accepted`
        : `${Who(event.by, me)} asked again`;
      return `Date moved from ${dayText(event.from)} to ${dayText(event.to)}${how}, ${when}. ${who}.`;
    }
    case "datePassed":
      return `Its date, ${dayText(event.due)}, passed before it was ${event.agreed ? "met" : "agreed"}.`;
    case "declined":
      return `${Who(event.by, me)} declined it.`;
    case "delivered":
      return event.daysLate ? `${Who(event.by, me)} reported it done, ${days(event.daysLate)} late.` : `${Who(event.by, me)} reported it done.`;
    case "notYet":
      return `${Who(event.by, me)} said it is not done yet.`;
    case "met":
      return event.daysLate ? `${Who(event.by, me)} confirmed it was met, ${days(event.daysLate)} late.` : `${Who(event.by, me)} confirmed it was met in time.`;
    case "notMet":
      return `${Who(event.by, me)} closed it as not met.`;
    case "explained":
      return event.because
        ? `${Who(event.by, me)} said why, naming ${event.because.kind === "expectation" ? event.because.expectation : event.because.decision} as the cause.`
        : `${Who(event.by, me)} said why.`;
    case "decisionLate":
      return `It was needed by ${onDayText(event.neededBy)} and had no answer.`;
    case "decided":
      return event.daysLate ? `${Who(event.by, me)} decided it, ${days(event.daysLate)} after it was needed.` : `${Who(event.by, me)} decided it.`;
  }
}

/** What was written with an event, when something was: a reason or a note. */
export function eventNote(event: SlipEvent): string | null {
  switch (event.kind) {
    case "dateMoved":
    case "declined":
    case "notYet":
      return event.reason;
    case "notMet":
      return event.note;
    case "explained":
      return event.note || null;
    default:
      return null;
  }
}

/** The summary under the level: what slipped first, when there is a cause. */
export function slipSummary(causes: readonly SlipCause[]): string | null {
  const first = causes[0];
  if (!first) return null;
  const id = first.kind === "expectation" ? first.expectation : first.decision;
  const more = causes.length - 1;
  return `It slipped first at ${id}, on ${onDayText(first.at)}${more > 0 ? `, and ${more === 1 ? "one more thing" : `${more} more things`} held it up` : ""}.`;
}
