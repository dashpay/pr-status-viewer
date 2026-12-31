// Joins the Decisions area to the app: tells the app store which pull
// requests open decisions stand in front of (the "Decision" tag, and "Needs
// me" for the viewer's), takes ⌘4 (Ctrl 4) to Needs me, and in a
// development browser opens `?view=decisions`, `?decision=<id>`,
// `?expectation=<id>`, `?question=<id>`, `?epic=<id>`,
// `?decisionsList=expectations|questions|roadmap|goals|log|inbox|local` or
// `?decisionsDialog=new|newExpectation|askQuestion|newEpic|category|settings`.
// Renders nothing.

import { useEffect, useMemo, useRef } from "react";
import { useApp } from "../../state/store";
import { focusIsBusy, hasMod, isDialogActive } from "../../lib/keys";
import { devParam } from "../../mock/devParams";
import { useDecisions } from "../state/store";
import { prDecisionIndex } from "../lib/prLinks";
import { EXPECTATIONS, NEEDS_ME, QUESTIONS, ROADMAP } from "../nav";

export function DecisionsBridge() {
  const enabled = useDecisions((s) => s.enabled);
  const open = useDecisions((s) => s.open);
  const viewer = useDecisions((s) => s.me?.login ?? null);
  const setPrDecisions = useApp((s) => s.setPrDecisions);
  const go = useApp((s) => s.setDecisionScreen);
  const setDialog = useDecisions((s) => s.setDialog);
  const index = useMemo(() => prDecisionIndex(open, viewer), [open, viewer]);

  useEffect(() => {
    if (enabled) setPrDecisions(index);
  }, [enabled, index, setPrDecisions]);

  // Dev aid: open a screen of the area at start-up.
  const applied = useRef(false);
  useEffect(() => {
    if (applied.current || !enabled) return;
    applied.current = true;
    const decision = devParam("decision");
    const expectation = devParam("expectation");
    const question = devParam("question");
    const epic = devParam("epic");
    const list = devParam("decisionsList");
    if (decision) go({ kind: "decision", id: decision, back: NEEDS_ME });
    else if (expectation) go({ kind: "expectation", id: expectation, back: EXPECTATIONS });
    else if (question) go({ kind: "question", id: question, back: QUESTIONS });
    else if (epic) go({ kind: "epic", id: epic, back: ROADMAP });
    else if (list === "expectations" || list === "questions" || list === "roadmap" || list === "goals" || list === "log" || list === "inbox" || list === "local") go({ kind: list });
    else if (devParam("view") === "decisions") go(NEEDS_ME);
    const dialog = devParam("decisionsDialog");
    if (dialog === "new" || dialog === "newExpectation" || dialog === "askQuestion" || dialog === "newEpic" || dialog === "category" || dialog === "settings") {
      setDialog({ kind: dialog });
    }
  }, [enabled, go, setDialog]);

  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "4" || !hasMod(e) || e.altKey || e.shiftKey || e.defaultPrevented) return;
      if (isDialogActive() || focusIsBusy(e.target) || focusIsBusy()) return;
      e.preventDefault();
      go(NEEDS_ME);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled, go]);

  return null;
}
