// A pull request's detail on a phone: a full screen over the list, with a
// back button at the top left and the iOS edge swipe back. It holds what the
// card leaves out (the whole title, the desktop row's second line, exact
// times) above the same detail the desktop shows under an open row, whose
// actions sit at the bottom, within thumb reach. The list stays mounted
// underneath, so going back lands at the same scroll position.

import { useEffect, useId, useRef, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import type { PullRequest } from "../../types";
import { subLineParts, timeCell } from "../../lib/format";
import { useEdgeSwipeBack } from "../../lib/gestures";
import { PrDetail } from "./PrDetail";
import { PrPills } from "./PrCard";
import { domId } from "./PrRow";
import "./PhoneDetail.css";

interface PhoneDetailProps {
  pr: PullRequest;
  now: number;
  onBack(): void;
}

export function PhoneDetail({ pr, now, onBack }: PhoneDetailProps) {
  const screen = useRef<HTMLDivElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  useEdgeSwipeBack(screen, onBack);

  useEffect(() => {
    back.current?.focus({ preventScroll: true });
  }, [pr.id]);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      onBack();
    }
  };

  const time = timeCell(pr, now);
  // The desktop row's second line, less the number (in the bar) and the author (first here).
  const meta = subLineParts(pr, now, { showRepo: false })
    .slice(1)
    .filter((part) => pr.isMine || part !== pr.author);

  return createPortal(
    <div
      ref={screen}
      className="phone-detail"
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      onKeyDown={onKeyDown}
    >
      <div className="phone-detail__bar">
        <button ref={back} type="button" className="phone-detail__back" onClick={onBack}>
          <svg viewBox="0 0 12 20" width="11" height="18" aria-hidden="true">
            <path d="M10 2 2 10l8 8" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          Back
        </button>
        <span className="phone-detail__where">
          <span className="phone-detail__repo">{pr.repo}</span> <span className="mono selectable">#{pr.number}</span>
        </span>
      </div>
      <div className="phone-detail__scroll">
        <div className="phone-detail__head">
          <h2 id={titleId} className="phone-detail__title selectable">
            {pr.isDraft && <span className="pr-card__draft">Draft</span>}
            {pr.title}
          </h2>
          <p className="phone-detail__meta">
            {pr.isMine ? "Yours" : `By ${pr.author}`}
            {meta.length > 0 && ` · ${meta.join(" · ")}`}
          </p>
          <PrPills pr={pr} now={now} />
          {time.title && <p className="phone-detail__time">{time.title}</p>}
        </div>
        <PrDetail pr={pr} now={now} id={`pr-detail-${domId(pr.id)}`} />
      </div>
    </div>,
    document.body,
  );
}
