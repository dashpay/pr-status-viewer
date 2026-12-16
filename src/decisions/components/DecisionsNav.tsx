// The "Decisions" group in the app's sidebar (and the phone's drawer): Needs
// me with its count, Goals, Team log, Inbox with a count of new drafts, then
// New decision and Settings. Renders nothing where the area is not wired in.

import { useDecisions } from "../state/store";
import { useApp } from "../../state/store";
import { listOf, NEEDS_ME, type DecisionListScreen } from "../nav";
import "./DecisionsNav.css";

const ROWS: { screen: DecisionListScreen; label: string }[] = [
  { screen: NEEDS_ME, label: "Needs me" },
  { screen: { kind: "goals" }, label: "Goals" },
  { screen: { kind: "log" }, label: "Team log" },
  { screen: { kind: "inbox" }, label: "Inbox" },
];

export function DecisionsNav({ onAction }: { onAction?(): void }) {
  const enabled = useDecisions((s) => s.enabled && s.mode === "app");
  const ready = useDecisions((s) => s.status === "ready");
  const needsMe = useDecisions((s) => s.needsMe.length);
  const inbox = useDecisions((s) => s.inbox.length);
  const goals = useDecisions((s) => s.features.goals);
  const setDialog = useDecisions((s) => s.setDialog);
  const screen = useApp((s) => s.decisionScreen);
  const go = useApp((s) => s.setDecisionScreen);
  if (!enabled) return null;
  const current = screen ? listOf(screen).kind : null;
  const open = (dialog: Parameters<typeof setDialog>[0]) => {
    onAction?.();
    setDialog(dialog);
  };

  return (
    <nav className="sidebar-section" aria-labelledby="sidebar-decisions">
      <h2 id="sidebar-decisions" className="sidebar-heading">
        Decisions
      </h2>
      <ul className="nav-list">
        {ROWS.filter((r) => r.screen.kind !== "goals" || goals).map(({ screen: s, label }) => {
          const on = current === s.kind;
          const count = s.kind === "needsMe" ? needsMe : s.kind === "inbox" ? inbox : null;
          return (
            <li key={s.kind} className="nav-row">
              <button type="button" className={`nav${on ? " on" : ""}`} aria-current={on ? "page" : undefined} onClick={() => go(s)}>
                <span className="nav-label">{label}</span>{" "}
                {count != null && ready && (
                  <span className={s.kind === "inbox" && count > 0 ? "n dl-nav__badge" : "n"}>
                    {count}{" "}
                    <span className="sr-only">{s.kind === "inbox" ? (count === 1 ? "draft" : "drafts") : count === 1 ? "decision" : "decisions"}</span>
                  </span>
                )}
              </button>
            </li>
          );
        })}
      </ul>
      <div className="dl-nav__actions">
        <button type="button" className="nav add" onClick={() => open({ kind: "new" })}>
          + New decision
        </button>
        <button type="button" className="nav dl-nav__settings" onClick={() => open({ kind: "settings" })}>
          Settings…
        </button>
      </div>
    </nav>
  );
}
