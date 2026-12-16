// Where the Decisions area is: which list, or which decision. The app keeps
// it in its store (`decisionScreen`; null while a pull request view shows),
// the web page in the address's hash, written by hand.

import type { DecisionId } from "./types";

export type DecisionListScreen = { kind: "needsMe" } | { kind: "goals" } | { kind: "log" } | { kind: "inbox" };

export type DecisionScreen =
  | DecisionListScreen
  /** One decision, and the list to go back to. */
  | { kind: "decision"; id: DecisionId; back: DecisionListScreen };

export const NEEDS_ME: DecisionListScreen = { kind: "needsMe" };

export const LIST_TITLE: Record<DecisionListScreen["kind"], string> = {
  needsMe: "Needs me",
  goals: "Goals",
  log: "Team log",
  inbox: "Inbox",
};

/** The heading for a screen: the list's name, or the decision's id. */
export function screenTitle(screen: DecisionScreen): string {
  return screen.kind === "decision" ? `Decision ${screen.id}` : LIST_TITLE[screen.kind];
}

/** The list a screen belongs to: itself, or the one a decision goes back to. */
export function listOf(screen: DecisionScreen): DecisionListScreen {
  return screen.kind === "decision" ? screen.back : screen;
}

const HASH: Record<DecisionListScreen["kind"], string> = {
  needsMe: "#/needs-me",
  goals: "#/goals",
  log: "#/log",
  inbox: "#/inbox",
};

/** `#/needs-me`, `#/log`, `#/inbox`, `#/goals`, or `#/d/D-12`. */
export function screenToHash(screen: DecisionScreen): string {
  return screen.kind === "decision" ? `#/d/${encodeURIComponent(screen.id)}` : HASH[screen.kind];
}

/** The screen a hash names. Anything it does not know is Needs me. */
export function hashToScreen(hash: string, back: DecisionListScreen = NEEDS_ME): DecisionScreen {
  const path = hash.replace(/^#/, "");
  const decision = /^\/d\/([^/?#]+)$/.exec(path);
  if (decision) return { kind: "decision", id: decodeURIComponent(decision[1]), back };
  for (const [kind, h] of Object.entries(HASH) as [DecisionListScreen["kind"], string][]) {
    if (h === `#${path}`) return { kind } as DecisionListScreen;
  }
  return NEEDS_ME;
}

export function sameScreen(a: DecisionScreen | null, b: DecisionScreen | null): boolean {
  if (a == null || b == null) return a === b;
  if (a.kind === "decision") return b.kind === "decision" && a.id === b.id;
  return a.kind === b.kind;
}
