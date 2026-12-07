// Which layout the UI uses, and the one place that tells the page.
//
// The phone layout follows `appInfo.platform`, never the window's width: a
// narrow desktop window keeps the desktop layout. Phone styles are keyed on
// `:root[data-layout="phone"]`; components that behave differently on a
// phone ask `useIsPhone()`.

import { useEffect } from "react";
import { useApp } from "../state/store";

/** The attribute on `<html>` that phone styles key on. */
export const LAYOUT_ATTRIBUTE = "data-layout";

/** True when the app runs on a phone. */
export function useIsPhone(): boolean {
  return useApp((s) => s.appInfo.platform === "phone");
}

/** True when this build can build and open example apps. */
export function useCanRun(): boolean {
  return useApp((s) => s.appInfo.canRun);
}

/**
 * Sets `data-layout="phone"` on `<html>` while on a phone and removes it
 * otherwise, and keeps `--keyboard` and `--viewport-height` up to date from
 * the visual viewport while on a phone. Call it once, from the shell.
 */
export function useLayoutAttribute(): void {
  const phone = useIsPhone();
  useEffect(() => {
    const root = document.documentElement;
    if (!phone) {
      root.removeAttribute(LAYOUT_ATTRIBUTE);
      return;
    }
    root.setAttribute(LAYOUT_ATTRIBUTE, "phone");
    const stopViewport = followVisualViewport(root);
    return () => {
      stopViewport();
      root.removeAttribute(LAYOUT_ATTRIBUTE);
    };
  }, [phone]);
}

/**
 * The on-screen keyboard covers the bottom of the layout viewport without
 * resizing it (iOS), so sheets and focused inputs would sit behind it. The
 * visual viewport shrinks instead; publish the difference as `--keyboard`.
 */
function followVisualViewport(root: HTMLElement): () => void {
  const vv = typeof window === "undefined" ? undefined : window.visualViewport;
  if (!vv) return () => undefined;
  const update = () => {
    const covered = Math.max(0, Math.round(window.innerHeight - vv.height - vv.offsetTop));
    root.style.setProperty("--keyboard", `${covered}px`);
    root.style.setProperty("--viewport-height", `${Math.round(vv.height)}px`);
  };
  update();
  vv.addEventListener("resize", update);
  vv.addEventListener("scroll", update);
  return () => {
    vv.removeEventListener("resize", update);
    vv.removeEventListener("scroll", update);
    root.style.removeProperty("--keyboard");
    root.style.removeProperty("--viewport-height");
  };
}
