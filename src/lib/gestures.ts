// Touch gestures for the phone layout: pull to refresh and the edge swipe
// back. Both move elements by writing styles directly, so a moving finger
// re-renders nothing; React only hears about phase changes.

import { useEffect, useRef, type RefObject } from "react";

/** How far (px, after resistance) the list must be pulled to start a sync. */
export const PULL_THRESHOLD = 64;
/** The furthest the indicator follows the finger. */
const PULL_MAX = 96;
/** The finger moves this far for each pixel the indicator moves. */
const PULL_RESISTANCE = 2;
/** Movement (px) before a touch is read as a pull or a scroll. */
const SLOP = 6;

export type PullPhase = "idle" | "pulling" | "armed";

interface PullOptions {
  /** The scrolling list. A pull only starts when it is scrolled to the top. */
  scroller: RefObject<HTMLElement | null>;
  /** Receives the pull distance in px on every move, and 0 at rest. */
  onPull(distance: number): void;
  onPhase(phase: PullPhase): void;
  /** Called when the user lets go past the threshold. */
  onRefresh(): void;
  enabled: boolean;
}

/**
 * Pull to refresh on `scroller`. Only a touch that starts with the list at
 * its top and moves mostly downward becomes a pull; anything else is left to
 * normal scrolling, so the two never fight.
 */
export function usePullToRefresh({ scroller, onPull, onPhase, onRefresh, enabled }: PullOptions): void {
  const cb = useRef({ onPull, onPhase, onRefresh });
  cb.current = { onPull, onPhase, onRefresh };

  useEffect(() => {
    const el = scroller.current;
    if (!el || !enabled) return;
    let startX = 0;
    let startY = 0;
    // null: not decided yet; true: this touch is a pull; false: a scroll.
    let pulling: boolean | null = null;
    let distance = 0;
    let phase: PullPhase = "idle";
    let tracking = false;

    const setPhase = (next: PullPhase) => {
      if (next === phase) return;
      phase = next;
      cb.current.onPhase(next);
    };

    const onStart = (e: TouchEvent) => {
      tracking = e.touches.length === 1 && el.scrollTop <= 0;
      if (!tracking) return;
      startX = e.touches[0].clientX;
      startY = e.touches[0].clientY;
      pulling = null;
      distance = 0;
    };

    const onMove = (e: TouchEvent) => {
      if (!tracking || pulling === false) return;
      const dx = e.touches[0].clientX - startX;
      const dy = e.touches[0].clientY - startY;
      if (pulling === null) {
        if (Math.abs(dx) < SLOP && Math.abs(dy) < SLOP) return;
        pulling = dy > 0 && dy > Math.abs(dx) && el.scrollTop <= 0;
        if (!pulling) return;
      }
      // Ours from here: keep the list (and the page) from bouncing as well.
      if (e.cancelable) e.preventDefault();
      distance = Math.max(0, Math.min(PULL_MAX, dy / PULL_RESISTANCE));
      cb.current.onPull(distance);
      setPhase(distance >= PULL_THRESHOLD ? "armed" : "pulling");
    };

    const onEnd = () => {
      if (!tracking) return;
      tracking = false;
      if (pulling && distance >= PULL_THRESHOLD) cb.current.onRefresh();
      pulling = null;
      distance = 0;
      cb.current.onPull(0);
      setPhase("idle");
    };

    el.addEventListener("touchstart", onStart, { passive: true });
    el.addEventListener("touchmove", onMove, { passive: false });
    el.addEventListener("touchend", onEnd);
    el.addEventListener("touchcancel", onEnd);
    return () => {
      el.removeEventListener("touchstart", onStart);
      el.removeEventListener("touchmove", onMove);
      el.removeEventListener("touchend", onEnd);
      el.removeEventListener("touchcancel", onEnd);
    };
  }, [scroller, enabled]);
}

/** Touches that start this close to the left edge (px, past the safe area) may swipe back. */
const EDGE = 24;

/**
 * The iOS edge swipe back on a full-screen view: a touch that starts at the
 * left edge and moves right drags `screen` with the finger; letting go past
 * a third of the width (or with a quick flick) calls `onBack`, otherwise it
 * springs back. Vertical moves are left to scrolling.
 */
export function useEdgeSwipeBack(screen: RefObject<HTMLElement | null>, onBack: () => void): void {
  const back = useRef(onBack);
  back.current = onBack;

  useEffect(() => {
    const el = screen.current;
    if (!el) return;
    let startX = 0;
    let startY = 0;
    let startT = 0;
    let dx = 0;
    let swiping: boolean | null = null;
    let tracking = false;
    const safeLeft = () => parseFloat(getComputedStyle(el).paddingLeft) || 0;

    const onStart = (e: TouchEvent) => {
      const t = e.touches[0];
      tracking = e.touches.length === 1 && t.clientX <= EDGE + safeLeft();
      if (!tracking) return;
      startX = t.clientX;
      startY = t.clientY;
      startT = e.timeStamp;
      swiping = null;
      dx = 0;
    };

    const onMove = (e: TouchEvent) => {
      if (!tracking || swiping === false) return;
      const mx = e.touches[0].clientX - startX;
      const my = e.touches[0].clientY - startY;
      if (swiping === null) {
        if (Math.abs(mx) < SLOP && Math.abs(my) < SLOP) return;
        swiping = mx > 0 && mx > Math.abs(my);
        if (!swiping) return;
        el.classList.add("is-swiping");
      }
      if (e.cancelable) e.preventDefault();
      dx = Math.max(0, mx);
      el.style.transform = `translateX(${dx}px)`;
    };

    const onEnd = (e: TouchEvent) => {
      if (!tracking) return;
      tracking = false;
      if (!swiping) return;
      el.classList.remove("is-swiping");
      const speed = dx / Math.max(1, e.timeStamp - startT);
      if (dx > el.clientWidth / 3 || speed > 0.6) {
        el.style.transform = `translateX(${el.clientWidth}px)`;
        back.current();
      } else {
        el.style.transform = "";
      }
      swiping = null;
    };

    el.addEventListener("touchstart", onStart, { passive: true });
    el.addEventListener("touchmove", onMove, { passive: false });
    el.addEventListener("touchend", onEnd);
    el.addEventListener("touchcancel", onEnd);
    return () => {
      el.removeEventListener("touchstart", onStart);
      el.removeEventListener("touchmove", onMove);
      el.removeEventListener("touchend", onEnd);
      el.removeEventListener("touchcancel", onEnd);
    };
  }, [screen]);
}
