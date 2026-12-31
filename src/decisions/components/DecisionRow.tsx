// One decision in a list: importance, the "cannot be undone" mark, the
// question and the "Only on this Mac" and "Closed by an agent" tags on the
// first line; its id, what it
// frees, the project, its age and due date on the second; on the right, the
// grader's pick and whether the author agrees, or the author's own pick when
// nobody asked for a grading. A press opens it.

import { memo } from "react";
import type { DecisionView } from "../types";
import { ageText, agreementText, closedByAgentText, dueText, graderPick, isLocal, isRestricted, statusText } from "../lib/text";
import { TOGETHER_LABEL } from "../lib/togetherText";
import { ClosedByAgentTag, IrreversibleMark, LetterBadge, LevelPill, LocalTag, RestrictedTag } from "./Marks";
import "./DecisionRow.css";

interface DecisionRowProps {
  view: DecisionView;
  now: number;
  onOpen(id: string): void;
  /** Show where it stands (for lists that mix statuses). */
  showStatus?: boolean;
}

function DecisionRowImpl({ view, now, onOpen, showStatus = false }: DecisionRowProps) {
  const d = view.decision;
  const pick = graderPick(view);
  const agreement = agreementText(view);
  const due = dueText(d.dueAt, now);
  const where = [d.project, d.area].filter(Boolean).join(" · ");
  const closed = closedByAgentText(d);
  const disagree = view.picks === "disagree" && view.stale.length === 0;
  return (
    <button type="button" className="dl-row" data-dl-row={d.id} onClick={() => onOpen(d.id)}>
      <span className="dl-row__main">
        {/* The spaces between parts keep the row's accessible name readable; flex layout ignores them. */}
        <span className="dl-row__title">
          <LevelPill level={view.level} overridden={d.importance.overridden != null} />{" "}
          {d.cannotBeUndone && <IrreversibleMark />}{" "}
          <span className="dl-row__question">{d.question}</span>{" "}
          {isLocal(d) && <LocalTag />} {isRestricted(d) && <RestrictedTag />} {closed && <ClosedByAgentTag title={closed} />}
        </span>{" "}
        <span className="dl-row__sub">
          <span className="mono">{d.id}</span>
          {showStatus && <span> · {statusText(d.status)}</span>}
          <span> · {view.freesText}</span>
          {where && <span> · {where}</span>}
          <span> · {ageText(d.createdAt, now)}</span>
          {view.together && <span> · {TOGETHER_LABEL[view.together.state]}</span>}
          {due && <span className="dl-row__due"> · {due}</span>}
        </span>
      </span>{" "}
      <span className="dl-row__pick">
        {pick ? (
          <span className="dl-row__grader">
            Grader picks {pick.option}{" "}
            {pick.letter && <LetterBadge letter={pick.letter} label={`Grade ${pick.letter}`} />}
          </span>
        ) : null}{" "}
        <span className={`dl-row__agree${disagree ? " disagree" : ""}${view.stale.length ? " stale" : ""}`}>{agreement}</span>
      </span>
    </button>
  );
}

export const DecisionRow = memo(DecisionRowImpl);
