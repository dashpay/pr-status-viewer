// "Decision" on a pull request's row and card: an open decision stands in
// its way. A press opens that decision; its tooltip and accessible name say
// which. Nothing shows without decisions.

import type { MouseEvent } from "react";
import { useApp } from "../../state/store";
import type { PullRequest } from "../../types";
import { marksFor, tagLabel, tagTitle } from "../lib/prLinks";
import { NEEDS_ME } from "../nav";
import "./DecisionTag.css";

export function DecisionTag({ pr }: { pr: Pick<PullRequest, "repo" | "number"> }) {
  const marks = useApp((s) => marksFor(s.prDecisions, pr));
  const go = useApp((s) => s.setDecisionScreen);
  if (marks.length === 0) return null;
  const first = marks[0];
  const mine = marks.some((m) => m.mine);
  const open = (e: MouseEvent) => {
    // The row and the card open the pull request on a press; this opens the decision instead.
    e.stopPropagation();
    go({ kind: "decision", id: first.id, back: NEEDS_ME });
  };
  return (
    <button
      type="button"
      className={`pr-dtag${mine ? " mine" : ""}`}
      title={tagTitle(marks)}
      aria-label={`${tagLabel(marks)}: ${first.id}, ${first.question}${mine ? ", yours to take" : ""}. Open it`}
      onClick={open}
    >
      {tagLabel(marks)}
    </button>
  );
}
