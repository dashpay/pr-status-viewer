// The decisions a person can move off this Mac: their own open ones.

import type { DecisionView, Visibility } from "../types";
import { isLocal, sameLogin } from "./text";

/** The viewer's open decisions kept on this computer only, in the order of `open`. */
export function movableLocal(open: DecisionView[], me: string | null): DecisionView[] {
  return open.filter((v) => isLocal(v.decision) && sameLogin(v.decision.decider, me));
}

/** What each local decision can become, in the order offered. A new type is a line here. */
export const MOVE_CHOICES: readonly { to: Visibility; label: string }[] = [
  { to: "local", label: "Stay on this Mac" },
  { to: "restricted", label: "Restricted" },
  { to: "team", label: "The whole team" },
];
