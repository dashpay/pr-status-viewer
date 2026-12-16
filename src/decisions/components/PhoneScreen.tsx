// A full screen over the list on a phone, as a pull request's detail is
// (table/PhoneDetail, whose look it shares): Back at the top left, the iOS
// edge swipe, Esc, and the list kept underneath so going back keeps its place.

import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useEdgeSwipeBack } from "../../lib/gestures";
import "../../components/table/PhoneDetail.css";
import "./PhoneScreen.css";

export function PhoneScreen({ title, backLabel, onBack, children }: { title: string; backLabel: string; onBack(): void; children: ReactNode }) {
  const screen = useRef<HTMLDivElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  useEdgeSwipeBack(screen, onBack);

  useEffect(() => {
    back.current?.focus({ preventScroll: true });
  }, [title]);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      onBack();
    }
  };

  return createPortal(
    <div ref={screen} className="phone-detail dl-phone-screen" role="dialog" aria-modal="true" aria-labelledby={titleId} onKeyDown={onKeyDown}>
      <div className="phone-detail__bar">
        <button ref={back} type="button" className="phone-detail__back" onClick={onBack}>
          <svg viewBox="0 0 12 20" width="11" height="18" aria-hidden="true">
            <path d="M10 2 2 10l8 8" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          {backLabel}
        </button>
        <span className="phone-detail__where mono" id={titleId}>
          {title}
        </span>
      </div>
      <div className="phone-detail__scroll">{children}</div>
    </div>,
    document.body,
  );
}
