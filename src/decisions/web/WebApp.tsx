// The web page's frame: a bar with the area's name, its views (Needs me,
// Expectations, Questions, Roadmap, Meetings, Goals, Team log, Inbox, with
// counts), New decision, Settings and who is signed in; the area under it.
// The screen follows the address's hash, written by hand: `#/needs-me`,
// `#/expectations`, `#/questions`, `#/roadmap`, `#/meetings`, `#/goals`,
// `#/d/D-12`, `#/e/E-7`, `#/q/Q-3`, `#/r/R-3`, `#/m/M-4`, `#/log`, `#/inbox`,
// so Back and links work.

import { lazy, Suspense, useEffect, useRef } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useApp } from "../../state/store";
import { useDecisions } from "../state/store";
import { EXPECTATIONS, GOALS, hashToScreen, listOf, MEETINGS, NEEDS_ME, QUESTIONS, ROADMAP, sameScreen, screenToHash, type DecisionListScreen } from "../nav";
import { DecisionsArea } from "../components/DecisionsArea";
import "./WebApp.css";

// The dialogs are a chunk of their own, as they are in the app (`App.tsx`),
// which keeps this page's main chunk under 500 kB. The page fetches it as it
// opens, so a dialog shows at once. When the chunk cannot be fetched (a page
// left open across a release, or no network), a dialog says so in one line
// and the rest of the page stays.
const loadDialogs = () =>
  import("../components/DecisionsDialogs").then(
    (m) => ({ default: m.DecisionsDialogs }),
    () => ({ default: DialogsNotLoaded }),
  );
const DecisionsDialogs = lazy(loadDialogs);

function DialogsNotLoaded() {
  const asked = useDecisions((s) => s.dialog != null);
  const setDialog = useDecisions((s) => s.setDialog);
  if (!asked) return null;
  const close = () => setDialog(null);
  return (
    <Dialog title="This part of the page could not be loaded" description="Reload the page to use it." size="sm" onClose={close}>
      <div className="dialog-actions">
        <button type="button" className="btn" onClick={close}>
          Close
        </button>
      </div>
    </Dialog>
  );
}

const LINKS: { screen: DecisionListScreen; label: string }[] = [
  { screen: NEEDS_ME, label: "Needs me" },
  { screen: EXPECTATIONS, label: "Expectations" },
  { screen: QUESTIONS, label: "Questions" },
  { screen: ROADMAP, label: "Roadmap" },
  { screen: MEETINGS, label: "Meetings" },
  { screen: GOALS, label: "Goals" },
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
  useEffect(() => {
    void loadDialogs();
  }, []);
  const screen = useApp((s) => s.decisionScreen);
  const me = useDecisions((s) => s.me?.login ?? null);
  const ready = useDecisions((s) => s.status === "ready" && s.connection?.state !== "signedOut");
  const waiting = useDecisions((s) => s.needsMe.length);
  const drafts = useDecisions((s) => s.inbox.length);
  const needYou = useDecisions((s) => s.needsMeExpectations.length);
  const expectations = useDecisions((s) => s.features.expectations);
  const questions = useDecisions((s) => s.features.questions);
  const forYou = useDecisions((s) => s.needsMeQuestions.length);
  const roadmap = useDecisions((s) => s.features.roadmap);
  const meetings = useDecisions((s) => s.features.meetings);
  const waitingDrafts = useDecisions((s) => s.meetingDrafts);
  const setDialog = useDecisions((s) => s.setDialog);
  const current = screen ? listOf(screen).kind : "needsMe";

  return (
    <div className="dw">
      <header className="dw-bar">
        <span className="dw-name">Decisions</span>
        {ready && (
          <nav className="dw-nav" aria-label="Decisions">
            {LINKS.filter(
              (l) =>
                (l.screen.kind !== "expectations" || expectations) &&
                (l.screen.kind !== "questions" || questions) &&
                (l.screen.kind !== "roadmap" || roadmap) &&
                (l.screen.kind !== "goals" || roadmap) &&
                (l.screen.kind !== "meetings" || meetings),
            ).map(({ screen: s, label }) => {
              const count =
                s.kind === "needsMe"
                  ? waiting
                  : s.kind === "inbox"
                    ? drafts
                    : s.kind === "expectations" && needYou > 0
                      ? needYou
                      : s.kind === "questions" && forYou > 0
                        ? forYou
                        : s.kind === "meetings" && waitingDrafts > 0
                          ? waitingDrafts
                          : null;
              return (
                <a key={s.kind} className="dw-link" href={screenToHash(s)} aria-current={current === s.kind ? "page" : undefined}>
                  {label}
                  {count != null && (
                    <span className="dw-link__n">
                      {count}
                      <span className="sr-only">
                        {s.kind === "inbox"
                          ? " drafts"
                          : s.kind === "expectations"
                            ? " that need you"
                            : s.kind === "questions"
                              ? " that wait on you"
                              : s.kind === "meetings"
                                ? waitingDrafts === 1
                                  ? " draft waiting"
                                  : " drafts waiting"
                                : " waiting for you"}
                      </span>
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
      <Suspense fallback={null}>
        <DecisionsDialogs />
      </Suspense>
    </div>
  );
}
