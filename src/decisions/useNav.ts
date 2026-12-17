// Moving around the Decisions area. The screen lives in the app store
// (`decisionScreen`), in the app and on the web page alike; the web page
// mirrors it into the address's hash.

import { useCallback } from "react";
import { useApp } from "../state/store";
import { listOf, NEEDS_ME, type DecisionListScreen, type DecisionScreen } from "./nav";
import type { DecisionId, EpicId, ExpectationId, QuestionId } from "./types";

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

/** Opens the page of one decision, expectation, question or epic; Back returns to the list that is showing now. */
function useOpen(kind: "decision" | "expectation" | "question" | "epic"): (id: string, back?: DecisionListScreen) => void {
  const go = useGo();
  const current = useApp((s) => s.decisionScreen);
  return useCallback(
    (id: string, back?: DecisionListScreen) => go({ kind, id, back: back ?? (current ? listOf(current) : NEEDS_ME) }),
    [go, current, kind],
  );
}

/** Opens a decision; Back returns to the list that is showing now. */
export function useOpenDecision(): (id: DecisionId, back?: DecisionListScreen) => void {
  return useOpen("decision");
}

/** Opens an expectation; Back returns to the list that is showing now. */
export function useOpenExpectation(): (id: ExpectationId, back?: DecisionListScreen) => void {
  return useOpen("expectation");
}

/** Opens a question; Back returns to the list that is showing now. */
export function useOpenQuestion(): (id: QuestionId, back?: DecisionListScreen) => void {
  return useOpen("question");
}

/** Opens an epic of the roadmap; Back returns to the list that is showing now. */
export function useOpenEpic(): (id: EpicId, back?: DecisionListScreen) => void {
  return useOpen("epic");
}
