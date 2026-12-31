// Where the Decisions area is: which list, which decision, which expectation,
// which question, which roadmap epic or which meeting. The app keeps it in its
// store (`decisionScreen`; null while a pull request view shows), the web page
// in the address's hash, written by hand.

import type { DecisionId, EpicId, ExpectationId, MeetingId, QuestionId } from "./types";

export type DecisionListScreen =
  | { kind: "needsMe" }
  | { kind: "expectations" }
  | { kind: "questions" }
  | { kind: "roadmap" }
  | { kind: "meetings" }
  | { kind: "goals" }
  | { kind: "log" }
  | { kind: "inbox" }
  /** The viewer's open decisions kept on this computer only, to say who can read each from now on. Desktop only. */
  | { kind: "local" };

export type DecisionScreen =
  | DecisionListScreen
  /** One decision, and the list to go back to. */
  | { kind: "decision"; id: DecisionId; back: DecisionListScreen }
  /** One expectation, and the list to go back to. */
  | { kind: "expectation"; id: ExpectationId; back: DecisionListScreen }
  /** One question a person asked another, and the list to go back to. */
  | { kind: "question"; id: QuestionId; back: DecisionListScreen }
  /** One epic of the roadmap, and the list to go back to. */
  | { kind: "epic"; id: EpicId; back: DecisionListScreen }
  /** One of the viewer's meetings, and the list to go back to. */
  | { kind: "meeting"; id: MeetingId; back: DecisionListScreen };

export const NEEDS_ME: DecisionListScreen = { kind: "needsMe" };
export const EXPECTATIONS: DecisionListScreen = { kind: "expectations" };
export const QUESTIONS: DecisionListScreen = { kind: "questions" };
export const ROADMAP: DecisionListScreen = { kind: "roadmap" };
export const MEETINGS: DecisionListScreen = { kind: "meetings" };
export const GOALS: DecisionListScreen = { kind: "goals" };

export const LOCAL: DecisionListScreen = { kind: "local" };

export const LIST_TITLE: Record<DecisionListScreen["kind"], string> = {
  needsMe: "Needs me",
  expectations: "Expectations",
  questions: "Questions",
  roadmap: "Roadmap",
  meetings: "Meetings",
  goals: "Goals",
  log: "Team log",
  inbox: "Inbox",
  local: "Only on this Mac",
};

/** The heading for a screen: the list's name, or the id of the decision, the expectation, the question, the epic or the meeting. */
export function screenTitle(screen: DecisionScreen): string {
  if (screen.kind === "decision") return `Decision ${screen.id}`;
  if (screen.kind === "expectation") return `Expectation ${screen.id}`;
  if (screen.kind === "question") return `Question ${screen.id}`;
  if (screen.kind === "epic") return `Epic ${screen.id}`;
  if (screen.kind === "meeting") return `Meeting ${screen.id}`;
  return LIST_TITLE[screen.kind];
}

/** True for the page of one decision, one expectation, one question, one epic or one meeting. */
export function isPage(screen: DecisionScreen): screen is Exclude<DecisionScreen, DecisionListScreen> {
  return (
    screen.kind === "decision" || screen.kind === "expectation" || screen.kind === "question" || screen.kind === "epic" || screen.kind === "meeting"
  );
}

/** The list a screen belongs to: itself, or the one a page goes back to. */
export function listOf(screen: DecisionScreen): DecisionListScreen {
  return isPage(screen) ? screen.back : screen;
}

const HASH: Record<DecisionListScreen["kind"], string> = {
  needsMe: "#/needs-me",
  expectations: "#/expectations",
  questions: "#/questions",
  roadmap: "#/roadmap",
  meetings: "#/meetings",
  goals: "#/goals",
  log: "#/log",
  inbox: "#/inbox",
  local: "#/local",
};

/** `#/needs-me`, `#/expectations`, `#/questions`, `#/roadmap`, `#/meetings`, `#/log`, `#/inbox`, `#/goals`, `#/d/D-12`, `#/e/E-7`, `#/q/Q-3`, `#/r/R-3` or `#/m/M-4`. */
export function screenToHash(screen: DecisionScreen): string {
  if (screen.kind === "decision") return `#/d/${encodeURIComponent(screen.id)}`;
  if (screen.kind === "expectation") return `#/e/${encodeURIComponent(screen.id)}`;
  if (screen.kind === "question") return `#/q/${encodeURIComponent(screen.id)}`;
  if (screen.kind === "epic") return `#/r/${encodeURIComponent(screen.id)}`;
  if (screen.kind === "meeting") return `#/m/${encodeURIComponent(screen.id)}`;
  return HASH[screen.kind];
}

/** The screen a hash names. Anything it does not know is Needs me. */
export function hashToScreen(hash: string, back: DecisionListScreen = NEEDS_ME): DecisionScreen {
  const path = hash.replace(/^#/, "");
  const decision = /^\/d\/([^/?#]+)$/.exec(path);
  if (decision) return { kind: "decision", id: decodeURIComponent(decision[1]), back };
  const expectation = /^\/e\/([^/?#]+)$/.exec(path);
  if (expectation) return { kind: "expectation", id: decodeURIComponent(expectation[1]), back };
  const question = /^\/q\/([^/?#]+)$/.exec(path);
  if (question) return { kind: "question", id: decodeURIComponent(question[1]), back };
  const epic = /^\/r\/([^/?#]+)$/.exec(path);
  if (epic) return { kind: "epic", id: decodeURIComponent(epic[1]), back };
  const meeting = /^\/m\/([^/?#]+)$/.exec(path);
  if (meeting) return { kind: "meeting", id: decodeURIComponent(meeting[1]), back };
  for (const [kind, h] of Object.entries(HASH) as [DecisionListScreen["kind"], string][]) {
    if (h === `#${path}`) return { kind } as DecisionListScreen;
  }
  return NEEDS_ME;
}

export function sameScreen(a: DecisionScreen | null, b: DecisionScreen | null): boolean {
  if (a == null || b == null) return a === b;
  if (isPage(a)) return b.kind === a.kind && a.id === b.id;
  return a.kind === b.kind;
}
