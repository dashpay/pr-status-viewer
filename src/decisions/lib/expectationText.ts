// Words for expectations: core's own labels (`Standing::label`,
// `MoveKind::label`, `Trouble::label`, `Party::describe`, `About::describe`)
// and plain sentences for what the backend sends. Pure. Nothing here decides
// a rule: how an expectation stands, whose answer it waits on and which moves
// the viewer has all come from the backend's view.

import type { About, Cause, Expectation, ExpectationView, MoveKind, Party, SetByAgent, Standing, State, Step, Trouble } from "../types";
import { githubUrl, sameLogin } from "./text";

/** Core's `Standing::label`. */
export const STANDING_LABEL: Record<Standing, string> = {
  unanswered: "Not agreed yet",
  onTrack: "On track",
  atRisk: "At risk",
  late: "Late",
  met: "Met",
  metLate: "Met late",
  notMet: "Not met",
  declined: "Declined",
  withdrawn: "Withdrawn",
};

/** Core's `MoveKind::label`: the words on each move's button. */
export const MOVE_KIND_LABEL: Record<MoveKind, string> = {
  agree: "Agree",
  decline: "Decline",
  ask: "Ask a follow-up",
  counter: "Offer another date",
  answer: "Reply",
  accept: "Accept the date",
  hold: "Keep the date",
  propose: "Ask again",
  deliver: "Report as done",
  notYet: "Not done yet",
  confirm: "Confirm it was met",
  miss: "Close as not met",
  explain: "Say why",
  withdraw: "Withdraw",
};

/** Core's `Trouble::label`. */
export const TROUBLE_LABEL: Record<Trouble, string> = {
  late: "It is late.",
  notMet: "It was not met.",
  metLate: "It was met late.",
  declined: "It was declined.",
  neverAgreed: "Its date passed before it was agreed.",
  dateMoved: "Its date moved later than first asked.",
  dueAfterParent: "It is due after the expectation it serves.",
};

/** Core's `Expectation::is_open`: still between the two. A declined one is not open. */
export function isOpenExpectation(state: State): boolean {
  return ["proposed", "asked", "countered", "agreed", "delivered"].includes(state.state);
}

/** Core's `Party::answers`: the person themselves, or whoever answers for the team. */
export function answersFor(party: Party): string {
  return party.kind === "person" ? party.login : party.answers;
}

/** Core's `Party::describe`: `berenice`, or `the mobile team (bruno)`. */
export function partyText(party: Party): string {
  return party.kind === "person" ? party.login : `the ${party.team} team (${party.answers})`;
}

/** The party with the viewer named as "you": `you`, `bruno`, `the mobile team (you)`. */
export function partyTextFor(party: Party, me: string | null): string {
  if (party.kind === "person") return sameLogin(party.login, me) ? "you" : party.login;
  return sameLogin(party.answers, me) ? `the ${party.team} team (you)` : partyText(party);
}

/** "sam expects it of the mobile team (bruno)", "You expect it of bruno", "bruno expects it of you". */
export function betweenText(e: Pick<Expectation, "expectedBy" | "expectedOf">, me: string | null = null): string {
  const by = sameLogin(e.expectedBy, me) ? "You expect" : `${e.expectedBy} expects`;
  return `${by} it of ${partyTextFor(e.expectedOf, me)}`;
}

/** The mark on an expectation an agent set, on a row. */
export const SET_BY_AGENT_TAG = "Set by an agent";

/** Core's `SetByAgent::label`, with "you" for the viewer: "Set by an agent for sam", "Set by an agent for you". Null when a person set it. */
export function setByAgentText(e: Pick<Expectation, "expectedBy" | "setByAgent">, me: string | null = null): string | null {
  if (!e.setByAgent) return null;
  return `${SET_BY_AGENT_TAG} for ${sameLogin(e.expectedBy, me) ? "you" : e.expectedBy}`;
}

/** What the mark means to the viewer. */
export function setByAgentTitle(e: Pick<Expectation, "expectedBy">, me: string | null = null): string {
  return sameLogin(e.expectedBy, me)
    ? "An agent set this in your name. You may not have seen it before it was sent. You can withdraw it."
    : `An agent set this in ${e.expectedBy}'s name. ${e.expectedBy} may not have seen it before it was sent.`;
}

/** Older filings carry the mark on the record alone. */
export function stepAgent(e: Pick<Expectation, "exchange" | "setByAgent">, index: number): SetByAgent | null {
  const step = e.exchange[index];
  if (!step) return null;
  return step.setByAgent ?? (index === 0 ? e.setByAgent ?? null : null);
}

function agentSource(agent: SetByAgent): string {
  return `${agent.computer ? `, on ${agent.computer}` : ""}${agent.thread ? `, in thread ${agent.thread}` : ""}`;
}

export function stepAgentTitle(step: Step, agent: SetByAgent): string {
  return `An agent made this move in ${step.by}'s name${agentSource(agent)}.`;
}

/** Where it came from, as core's `SetByAgent::suffix` and the thread: "An agent, on decide on Sam's Mac, in thread thr_1". */
export function setByAgentSource(e: Pick<Expectation, "setByAgent">): string | null {
  return e.setByAgent ? `An agent${agentSource(e.setByAgent)}` : null;
}

/** A day (`2027-01-20`) as people write it. The day is the same wherever it is read. */
export function dayText(day: string): string {
  const t = Date.parse(`${day}T00:00:00Z`);
  if (Number.isNaN(t)) return day;
  return new Date(t).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
}

/** Today as a day in local time, for a date field's first value. */
export function localDay(offsetDays = 0, from: Date = new Date()): string {
  const d = new Date(from.getFullYear(), from.getMonth(), from.getDate() + offsetDays);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

const days = (n: number) => `${n} ${n === 1 ? "day" : "days"}`;

/** By how much it is or was late, in words, or null when it is not. */
export function lateText(view: Pick<ExpectationView, "standing" | "daysLate">): string | null {
  const n = view.daysLate;
  if (n == null || n <= 0) return null;
  switch (view.standing) {
    case "metLate":
      return `Met ${days(n)} late`;
    case "notMet":
      return `Closed ${days(n)} after its date`;
    default:
      return `${days(n)} late`;
  }
}

/** "Waits on you", "Waits on bruno", or null when it waits on nobody's answer. */
export function waitsOnText(view: Pick<ExpectationView, "waitsOn">, me: string | null): string | null {
  if (!view.waitsOn) return null;
  return sameLogin(view.waitsOn, me) ? "Waits on you" : `Waits on ${view.waitsOn}`;
}

/** "1 sub-expectation", "3 sub-expectations". */
export function subCountText(n: number): string {
  return `${n} ${n === 1 ? "sub-expectation" : "sub-expectations"}`;
}

/** What an expectation can be about, by name. */
export const ABOUT_KIND_LABEL: Record<About["kind"], string> = {
  epic: "Epic",
  issue: "Issue",
  pullRequest: "Pull request",
  decision: "Decision",
};

/** Core's `About::describe`, with a capital: "Epic dashpay/platform#7012", "Decision D-5". */
export function aboutText(about: About): string {
  const what = about.kind === "decision" ? about.decision : `${about.repo}#${about.number}`;
  return `${ABOUT_KIND_LABEL[about.kind]} ${what}`;
}

/** Where an epic, issue or pull request opens on GitHub. null for a decision, which opens in the app. */
export function aboutUrl(about: About): string | null {
  if (about.kind === "decision") return null;
  return githubUrl(about.repo, about.number, about.kind === "pullRequest" ? "pull" : "issues");
}

/** What an explanation names as the cause: "sub-expectation E-3", "decision D-15". */
export function causeText(cause: Cause): string {
  return cause.kind === "expectation" ? `sub-expectation ${cause.expectation}` : `decision ${cause.decision}`;
}

/**
 * One step of the exchange as one plain sentence: who, what, the date it
 * names and what they wrote. `first` is true for the proposal that filed it.
 */
export function stepSentence(step: Step, first: boolean, agent = step.setByAgent ?? null): string {
  const date = step.due ? dayText(step.due) : null;
  let what: string;
  switch (step.kind) {
    case "proposed":
      what = first ? `expected this${date ? ` by ${date}` : ""}` : `asked again${date ? `, for ${date}` : ""}`;
      break;
    case "agreed":
      what = `agreed${date ? ` to ${date}` : ""}`;
      break;
    case "declined":
      what = "declined";
      break;
    case "countered":
      what = `offered another date${date ? `, ${date}` : ""}`;
      break;
    case "asked":
      what = "asked a follow-up";
      break;
    case "answered":
      what = "replied";
      break;
    case "accepted":
      what = `accepted the date${date ? `, ${date}` : ""}`;
      break;
    case "held":
      what = `kept the date${date ? `, ${date}` : ""}`;
      break;
    case "delivered":
      what = "reported it as done";
      break;
    case "confirmed":
      what = "confirmed it was met";
      break;
    case "notYet":
      what = "said it is not done yet";
      break;
    case "missed":
      what = "closed it as not met";
      break;
    case "explained":
      what = step.because ? `said why, naming ${causeText(step.because)}` : "said why";
      break;
    case "withdrawn":
      what = "withdrew it";
      break;
  }
  const note = step.note?.trim();
  const by = agent ? `${step.by}, through an agent,` : step.by;
  return note ? `${by} ${what}: “${note}”` : `${by} ${what}.`;
}
