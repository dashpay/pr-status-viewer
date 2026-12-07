// Helpers for "Sign in with GitHub": the code's time left, the address
// the app may open, and the sentences that differ between desktop and phone.
import { useCallback, useEffect, useState } from "react";
import type { AppInfo, GithubAuth } from "../../types";

/** Milliseconds until the code stops working; 0 once it has. NaN-safe: an unreadable time counts as run out. */
export function codeTimeLeft(expiresAt: string, now: number): number {
  const end = Date.parse(expiresAt);
  if (Number.isNaN(end)) return 0;
  return Math.max(0, end - now);
}

/** "14:59", "0:05". Rounds up, so the last second shows "0:01", not "0:00". */
export function formatTimeLeft(ms: number): string {
  const s = Math.ceil(Math.max(0, ms) / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** The address as the user would type it: "github.com/login/device". */
export function shortUrl(url: string): string {
  return url.replace(/^https:\/\//, "").replace(/\/$/, "");
}

/** The only addresses the dialog opens: pages on https://github.com/. */
export function isGithubPage(url: string): boolean {
  try {
    const u = new URL(url);
    return u.protocol === "https:" && u.host === "github.com";
  } catch {
    return false;
  }
}

/** Whether the palette offers "Sign in with GitHub…". */
export function offersSignIn(appInfo: AppInfo, githubAuth: GithubAuth | null | undefined): boolean {
  return appInfo.githubSignIn && githubAuth !== "app";
}

/** Whether the palette offers "Sign out of GitHub…": only a sign-in made in this app can be undone. */
export function offersSignOut(githubAuth: GithubAuth | null | undefined): boolean {
  return githubAuth === "app";
}

/** What signing out does, in one sentence for the confirmation. */
export function signOutEffect(platform: AppInfo["platform"]): string {
  return platform === "desktop"
    ? "This deletes the sign-in you made in PR Status. PR Status will go back to the GitHub CLI’s sign-in if there is one."
    : "This deletes your GitHub sign-in on this phone. Sign in again to see your pull requests.";
}

/**
 * The current time, re-read every second and at once when the app comes back
 * to the front: the user leaves for the browser, and timers may not run
 * meanwhile, so the time is always read from the clock, never counted.
 * `tick` re-reads it now.
 */
export function useClock(): [now: number, tick: () => void] {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const tick = () => setNow(Date.now());
    const id = setInterval(tick, 1000);
    window.addEventListener("focus", tick);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(id);
      window.removeEventListener("focus", tick);
      document.removeEventListener("visibilitychange", tick);
    };
  }, []);
  const tick = useCallback(() => setNow(Date.now()), []);
  return [now, tick];
}
