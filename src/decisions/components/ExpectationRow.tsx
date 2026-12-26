// One expectation in a list: how it stands and what is expected on the
// first line, with "Answer overdue" when its answer is and "Set by an
// agent" when one set it; its id, who expects
// it of whom, whose answer it waits on and how many sub-expectations it has
// on the second; the date on the right, with the first date when it moved
// and by how much it is late. A sub-expectation listed under the one it
// serves starts with a ↳ and sits one step further in per level. A press
// opens it.

import { memo, type CSSProperties } from "react";
import type { ExpectationView } from "../types";
import { betweenText, dayText, lateText, setByAgentTitle, subCountText, waitsOnText } from "../lib/expectationText";
import { AnswerOverdueTag, SetByAgentTag, StandingPill } from "./Marks";
import "./DecisionRow.css";
import "./ExpectationRow.css";

interface ExpectationRowProps {
  view: ExpectationView;
  /** The viewer's login, to say "you". */
  me: string | null;
  onOpen(id: string): void;
  /** How many of its ancestors are listed above it: 0 at the left edge. */
  depth?: number;
  /** The expectation it serves, when that one is listed above it. */
  parent?: ExpectationView | null;
}

function ExpectationRowImpl({ view, me, onOpen, depth = 0, parent = null }: ExpectationRowProps) {
  const e = view.expectation;
  const waits = waitsOnText(view, me);
  const late = lateText(view);
  const subs = view.subExpectations.length;
  const nested = depth > 0 && parent != null;
  return (
    <button
      type="button"
      className={nested ? "dl-row ex-row nested" : "dl-row ex-row"}
      data-dl-row={e.id}
      data-ex-depth={nested ? depth : undefined}
      style={nested ? ({ "--ex-depth": depth } as CSSProperties) : undefined}
      onClick={() => onOpen(e.id)}
    >
      <span className="dl-row__main ex-row__main">
        {/* The spaces between parts keep the row's accessible name readable; flex layout ignores them. */}
        <span className="dl-row__title">
          {nested && (
            <>
              <span
                className="ex-row__nested"
                role="img"
                aria-label={`Serves ${parent.expectation.id}`}
                title={`Serves ${parent.expectation.id}: ${parent.expectation.what}`}
              >
                ↳
              </span>{" "}
            </>
          )}
          <StandingPill standing={view.standing} /> <span className="dl-row__question">{e.what}</span>{" "}
          {view.responseOverdue && <AnswerOverdueTag />} {e.setByAgent && <SetByAgentTag title={setByAgentTitle(e, me)} />}
        </span>{" "}
        <span className="dl-row__sub">
          <span className="mono">{e.id}</span>
          <span> · {betweenText(e, me)}</span>
          {waits && <span className="ex-row__waits"> · {waits}</span>}
          {subs > 0 && <span> · {subCountText(subs)}</span>}
        </span>
      </span>{" "}
      <span className="dl-row__pick ex-row__date">
        <span className="ex-row__due">By {dayText(e.due)}</span>{" "}
        {e.firstDue !== e.due && <span className="dim">First asked for {dayText(e.firstDue)}</span>}{" "}
        {late && <span className="ex-row__late">{late}</span>}
      </span>
    </button>
  );
}

export const ExpectationRow = memo(ExpectationRowImpl);
