// One pull request on a phone: a card of two or three lines in place of the
// desktop's row. The title (two lines at most), then number, author and age,
// then the status pills: needs you, the review's state and time, CI, the
// finding bubbles, the next step, T3 Code, conflicts, stacked, traits. A tap
// opens the detail screen, which says everything the card leaves out.

import { memo, type CSSProperties, type ReactNode } from "react";
import type { PullRequest } from "../../types";
import { nextStepRowLabel, relativeAgo, timeCell } from "../../lib/format";
import { statusCell } from "../../lib/findings";
import { t3RowTag } from "../../lib/merge";
import { traitLabel, traitsOf } from "../../lib/traits";
import { rowMarkerText } from "../../lib/run";
import { rowNextStepWithCue } from "../../lib/selfReview";
import { stackedLabel, type StackPlace } from "../../lib/stack";
import { intoText, offDefaultBase } from "../../lib/base";
import { useApp } from "../../state/store";
import { FindingBubble } from "./FindingBubbles";
import { CiMark, ConflictIcon, conflictText } from "./PrRow";
import { TraitIcon } from "./Traits";
import { DecisionTag } from "../../decisions/components/DecisionTag";
import "./PrCard.css";

interface PrCardProps {
  pr: PullRequest;
  now: number;
  showRepo: boolean;
  focused: boolean;
  /** The one card in the list that takes Tab focus. */
  tabStop: boolean;
  stack?: StackPlace;
  onOpen(id: string): void;
  onFocusRow(id: string): void;
  rowRef(id: string, el: HTMLElement | null): void;
}

/** "Reviewing · Phase 1 · ~20 min", "Queued #3 · ~45 min", "Reviewed 2 h ago", or null. */
export function reviewPillText(pr: PullRequest, now: number): string | null {
  const time = timeCell(pr, now);
  if (time.live) return time.text === "no estimate" ? time.live.text : `${time.live.text} · ${time.text}`;
  if (pr.lastReviewAt && time.text !== "—") return `Reviewed ${time.text}`;
  return null;
}

function PrCardImpl({ pr, now, showRepo, focused, tabStop, stack, onOpen, onFocusRow, rowRef }: PrCardProps) {
  const opened = relativeAgo(pr.createdAt, now);
  const classes = ["pr-card"];
  if (focused) classes.push("focused");
  if (pr.isDraft) classes.push("draft");
  if (stack) classes.push("stacked");
  const base = offDefaultBase(pr);
  if (base != null) classes.push("off-default");

  const meta: ReactNode[] = [];
  if (showRepo) meta.push(pr.repo);
  meta.push(
    <span key="n" className="mono">
      #{pr.number}
    </span>,
  );
  if (base != null) meta.push(intoText(base));
  if (!pr.isMine) meta.push(pr.author);
  if (opened) meta.push(`opened ${opened}`);

  return (
    <div
      ref={(el) => rowRef(pr.id, el)}
      className={classes.join(" ")}
      role="button"
      tabIndex={tabStop ? 0 : -1}
      aria-haspopup="dialog"
      data-pr-row={pr.id}
      style={stack ? ({ "--stack-depth": stack.depth } as CSSProperties) : undefined}
      data-stack-depth={stack?.depth}
      onClick={() => onOpen(pr.id)}
      onFocus={() => onFocusRow(pr.id)}
    >
      <div className="pr-card__title">
        {pr.isDraft && (
          <>
            <span className="pr-card__draft">Draft</span>
            <span className="sr-only">, </span>
          </>
        )}
        <span className="pr-card__title-text">{pr.title}</span>
      </div>
      <div className="pr-card__meta">
        {meta.map((part, i) => (
          <span key={i}>
            {i > 0 && " · "}
            {part}
          </span>
        ))}
      </div>
      <PrPills pr={pr} now={now} stack={stack} />
    </div>
  );
}

export const PrCard = memo(PrCardImpl);

/**
 * The status pills, on the card and at the top of the detail screen: needs
 * you, the review and its time, CI, findings, the next step, T3 Code, the
 * run, conflicts, stacked, traits. Every one says its state in words.
 */
export function PrPills({ pr, now, stack }: { pr: PullRequest; now: number; stack?: StackPlace }) {
  const time = timeCell(pr, now);
  const review = reviewPillText(pr, now);
  const cell = statusCell(pr);
  const next = nextStepRowLabel(pr);
  const t3Tag = t3RowTag(pr);
  const traits = traitsOf(pr);
  const running = useApp((s) => rowMarkerText(s.runJob, pr.id));
  return (
  <div className="pr-card__pills">
    {stack && (
      <span className="pr-card__pill pr-card__stacked">
        <span aria-hidden="true">↳ </span>
        {stackedLabel(stack.parent)}
      </span>
    )}
    {pr.needsMe && <span className="pr-card__pill pr-card__needs">Needs you</span>}
    {review && (
      <span className={`pr-card__pill pr-card__review${time.live ? ` ${time.live.tone}` : ""}`}>
        {time.live?.tone === "run" && <span className="dot" aria-hidden="true" />}
        {review}
      </span>
    )}
    <CiMark ci={pr.ci} />
    {cell.kind === "bubbles" ? (
      <>
        {cell.blocking && <FindingBubble bubble={cell.blocking} />}
        {cell.suggestion && <FindingBubble bubble={cell.suggestion} />}
      </>
    ) : (
      <span className={cell.tone === "draft" ? "pill draft" : "pr-card__pill pr-card__note"}>{cell.text}</span>
    )}
    {next && <span className="pr-card__pill pr-card__next">{rowNextStepWithCue(pr, next)}</span>}
    <DecisionTag pr={pr} />
    {t3Tag && <span className={`pr-row__t3 ${t3Tag.state}`}>{t3Tag.label}</span>}
    {running && <span className="pr-row__run">{running}</span>}
    {pr.hasConflicts && (
      <span className="pr-card__pill pr-card__conflicts">
        <ConflictIcon />
        <span>Conflicts</span>
        <span className="sr-only">: {conflictText(pr)}</span>
      </span>
    )}
    {traits.map((t) => (
      <span key={t.kind} className="pr-card__trait" role="img" aria-label={traitLabel(t)}>
        <TraitIcon kind={t.kind} />
      </span>
    ))}
  </div>
  );
}
