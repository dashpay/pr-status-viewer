// The web page's frame: a bar with the area's name, its views (Needs me,
// Team log, Inbox with counts), New decision, Settings and who is signed in;
// the area under it. The screen follows the address's hash, written by hand:
// `#/needs-me`, `#/d/D-12`, `#/log`, `#/inbox`, so Back and links work.

import { useEffect, useRef } from "react";
import { useApp } from "../../state/store";
import { useDecisions } from "../state/store";
import { hashToScreen, listOf, NEEDS_ME, sameScreen, screenToHash, type DecisionListScreen } from "../nav";
import { DecisionsArea } from "../components/DecisionsArea";
import { DecisionsDialogs } from "../components/DecisionsDialogs";
import "./WebApp.css";

const LINKS: { screen: DecisionListScreen; label: string }[] = [
  { screen: NEEDS_ME, label: "Needs me" },
  { screen: { kind: "log" }, label: "Team log" },
  { screen: { kind: "inbox" }, label: "Inbox" },
];

/** Keeps the Decisions screen and the address's hash in step, both ways. */
export function useHashScreen(): void {
  const screen = useApp((s) => s.decisionScreen);
  const go = useApp((s) => s.setDecisionScreen);
  const shown = useRef(screen);
  shown.current = screen;

  // The address to the screen: at start, and when the person follows a link or goes back.
  useEffect(() => {
    const read = () => {
      const now = shown.current;
      const next = hashToScreen(window.location.hash, now ? listOf(now) : NEEDS_ME);
      if (!sameScreen(now, next)) go(next);
    };
    read();
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, [go]);

  // The screen to the address, when the page moves by itself (opening a decision from a list).
  useEffect(() => {
    if (!screen) return;
    const hash = screenToHash(screen);
    if (window.location.hash !== hash) window.location.hash = hash;
  }, [screen]);
}

export function WebApp() {
  useHashScreen();
  const screen = useApp((s) => s.decisionScreen);
  const me = useDecisions((s) => s.me?.login ?? null);
  const ready = useDecisions((s) => s.status === "ready" && s.connection?.state !== "signedOut");
  const waiting = useDecisions((s) => s.needsMe.length);
  const drafts = useDecisions((s) => s.inbox.length);
  const setDialog = useDecisions((s) => s.setDialog);
  const current = screen ? listOf(screen).kind : "needsMe";

  return (
    <div className="dw">
      <header className="dw-bar">
        <span className="dw-name">Decisions</span>
        {ready && (
          <nav className="dw-nav" aria-label="Decisions">
            {LINKS.map(({ screen: s, label }) => {
              const count = s.kind === "needsMe" ? waiting : s.kind === "inbox" ? drafts : null;
              return (
                <a key={s.kind} className="dw-link" href={screenToHash(s)} aria-current={current === s.kind ? "page" : undefined}>
                  {label}
                  {count != null && (
                    <span className="dw-link__n">
                      {count}
                      <span className="sr-only">{s.kind === "inbox" ? " drafts" : " waiting for you"}</span>
                    </span>
                  )}
                </a>
              );
            })}
          </nav>
        )}
        <span className="dw-sp" />
        {ready && (
          <>
            <button type="button" className="btn" onClick={() => setDialog({ kind: "new" })}>
              New decision
            </button>
            <button type="button" className="btn ghost" onClick={() => setDialog({ kind: "settings" })}>
              Settings
            </button>
            {me && <span className="dw-me dim">{me}</span>}
          </>
        )}
      </header>
      <main className="dw-main" aria-label="Decisions">
        <DecisionsArea />
      </main>
      <DecisionsDialogs />
    </div>
  );
}
