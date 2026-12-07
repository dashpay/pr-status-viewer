// Pull to refresh for the phone's list: drag the list down from its top and
// let go past the line to start a sync. The indicator sits above the first
// group, grows with the finger, and says what letting go will do; once
// released it shows "Syncing…" until the sync is over.

import { useEffect, useRef, useState, type RefObject } from "react";
import { useApp } from "../../state/store";
import { usePullToRefresh, type PullPhase } from "../../lib/gestures";
import "./PullToRefresh.css";

/** How long "Syncing…" stays at least, so a quick sync still reads as one. */
const MIN_SHOW_MS = 600;

export function PullToRefresh({ scroller }: { scroller: RefObject<HTMLElement | null> }) {
  const refresh = useApp((s) => s.refresh);
  const syncing = useApp((s) => s.syncing);
  const box = useRef<HTMLDivElement>(null);
  const [phase, setPhase] = useState<PullPhase>("idle");
  const [refreshing, setRefreshing] = useState(false);
  const [started, setStarted] = useState(0);

  usePullToRefresh({
    scroller,
    enabled: true,
    onPull: (distance) => {
      if (box.current) box.current.style.height = distance > 0 ? `${distance}px` : "";
    },
    onPhase: setPhase,
    onRefresh: () => {
      setRefreshing(true);
      setStarted(Date.now());
      void refresh();
    },
  });

  // Done once the sync it started is over (and it has shown for a moment).
  useEffect(() => {
    if (!refreshing || syncing) return;
    const t = setTimeout(() => setRefreshing(false), Math.max(0, started + MIN_SHOW_MS - Date.now()));
    return () => clearTimeout(t);
  }, [refreshing, syncing, started]);

  const label = refreshing ? "Syncing…" : phase === "armed" ? "Release to sync" : "Pull to sync";
  const shown = refreshing || phase !== "idle";
  return (
    <div
      ref={box}
      className={`ptr${refreshing ? " refreshing" : ""}${phase === "armed" ? " armed" : ""}`}
      aria-hidden={!shown || undefined}
    >
      <span className="ptr__inner" role={refreshing ? "status" : undefined}>
        {refreshing ? (
          <span className="spinner" aria-hidden="true" />
        ) : (
          <svg className="ptr__arrow" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
            <path d="M6 1.5v8M2.5 6 6 9.5 9.5 6" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        )}
        {shown && label}
      </span>
    </div>
  );
}
