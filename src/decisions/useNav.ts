// Moving around the Decisions area. The screen lives in the app store
// (`decisionScreen`), in the app and on the web page alike; the web page
// mirrors it into the address's hash.

import { useCallback } from "react";
import { useApp } from "../state/store";
import { listOf, NEEDS_ME, type DecisionListScreen, type DecisionScreen } from "./nav";
import type { DecisionId } from "./types";

/** The screen showing, or Needs me when the area is closed. */
export function useScreen(): DecisionScreen {
  return useApp((s) => s.decisionScreen) ?? NEEDS_ME;
}

/** True while the Decisions area shows in the main pane. */
export function useDecisionsOpen(): boolean {
  return useApp((s) => s.decisionScreen != null);
}

export function useGo(): (screen: DecisionScreen) => void {
  return useApp((s) => s.setDecisionScreen);
}

/** Opens a decision; Back returns to the list that is showing now. */
export function useOpenDecision(): (id: DecisionId, back?: DecisionListScreen) => void {
  const go = useGo();
  const current = useApp((s) => s.decisionScreen);
  return useCallback(
    (id: DecisionId, back?: DecisionListScreen) =>
      go({ kind: "decision", id, back: back ?? (current ? listOf(current) : NEEDS_ME) }),
    [go, current],
  );
}
