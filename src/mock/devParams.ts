// Dev aid: query parameters that open a UI state at start-up in a browser,
// so a headless screenshot can show it (headless Chrome cannot tap).
//
//   ?drawer=1            the phone's views drawer, open
//   ?detail=<number>     the detail of the pull request with that number, open
//   ?palette=1           the command palette (on a phone: the search sheet), open
//   ?sheet=<name>        a dialog, open: merge or selfReview (for the PR named
//                        by ?detail=), add, track, follow (the first project), t3
//   ?view=runners        the Runners view (its data: ?runners=, mock/runners.ts)
//   ?safeArea=<o>        fake an iPhone's safe-area insets: portrait or landscape
//
// The main area's states come from the mock: ?mockState=noProjects,
// githubError, loading or loadError (mockApi.ts), and ?phone=1 makes it a phone.
//
// Read only in a development build outside Tauri; always undefined otherwise.

export function devParam(name: string): string | undefined {
  if (!import.meta.env.DEV || typeof window === "undefined") return undefined;
  if ("__TAURI_INTERNALS__" in window) return undefined;
  return new URLSearchParams(window.location.search).get(name) ?? undefined;
}
