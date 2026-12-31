// The "Decisions" group in the app's sidebar (and the phone's drawer): Needs
// me with its count, Expectations with a count of the ones that need the
// viewer, Questions with a count of the ones that wait on the viewer, Roadmap,
// Meetings with a count of the drafts that wait for the viewer, Goals, Team
// log, Inbox with a count of new drafts, Only on this Mac while the viewer has
// open decisions there (desktop only), then New decision and Settings.
// Renders nothing where the area is not wired in.

import { useDecisions } from "../state/store";
import { useApp } from "../../state/store";
import { EXPECTATIONS, LIST_TITLE, listOf, LOCAL, MEETINGS, NEEDS_ME, QUESTIONS, ROADMAP, type DecisionListScreen } from "../nav";
import { useIsPhone } from "../../lib/layout";
import { movableLocal } from "../lib/localDecisions";
import "./DecisionsNav.css";

const ROWS: { screen: DecisionListScreen; label: string }[] = [
  { screen: NEEDS_ME, label: "Needs me" },
  { screen: EXPECTATIONS, label: "Expectations" },
  { screen: QUESTIONS, label: "Questions" },
  { screen: ROADMAP, label: "Roadmap" },
  { screen: MEETINGS, label: "Meetings" },
  { screen: { kind: "goals" }, label: "Goals" },
  { screen: { kind: "log" }, label: "Team log" },
  { screen: { kind: "inbox" }, label: "Inbox" },
  { screen: LOCAL, label: LIST_TITLE.local },
];

/**
 * The rows that show a count: what one and what several of it are called,
 * whether the count is a badge, and whether it shows when it is zero.
 * Expectations, Questions and Meetings show one only while some need the viewer.
 */
const COUNTED: Partial<Record<DecisionListScreen["kind"], { unit: [string, string]; badge: boolean; atZero: boolean }>> = {
  needsMe: { unit: ["decision", "decisions"], badge: false, atZero: true },
  expectations: { unit: ["needs you", "need you"], badge: true, atZero: false },
  questions: { unit: ["waits on you", "wait on you"], badge: true, atZero: false },
  meetings: { unit: ["draft waiting", "drafts waiting"], badge: true, atZero: false },
  inbox: { unit: ["draft", "drafts"], badge: true, atZero: true },
  local: { unit: ["decision", "decisions"], badge: false, atZero: false },
};

export function DecisionsNav({ onAction }: { onAction?(): void }) {
  const enabled = useDecisions((s) => s.enabled && s.mode === "app");
  const ready = useDecisions((s) => s.status === "ready");
  const needsMe = useDecisions((s) => s.needsMe.length);
  const inbox = useDecisions((s) => s.inbox.length);
  const expectations = useDecisions((s) => s.features.expectations);
  const needYou = useDecisions((s) => s.needsMeExpectations.length);
  const questions = useDecisions((s) => s.features.questions);
  const forYou = useDecisions((s) => s.needsMeQuestions.length);
  const roadmap = useDecisions((s) => s.features.roadmap);
  const meetings = useDecisions((s) => s.features.meetings);
  const meetingDrafts = useDecisions((s) => s.meetingDrafts);
  const isPhone = useIsPhone();
  const local = useDecisions((s) => (s.features.local && !isPhone ? movableLocal(s.open, s.me?.login ?? null).length : 0));
  const setDialog = useDecisions((s) => s.setDialog);
  const screen = useApp((s) => s.decisionScreen);
  const go = useApp((s) => s.setDecisionScreen);
  if (!enabled) return null;
  const current = screen ? listOf(screen).kind : null;
  const counts: Partial<Record<DecisionListScreen["kind"], number>> = { needsMe, expectations: needYou, questions: forYou, meetings: meetingDrafts, inbox, local };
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
        {ROWS.filter(
          (r) =>
            (r.screen.kind !== "goals" || roadmap) &&
            (r.screen.kind !== "expectations" || expectations) &&
            (r.screen.kind !== "questions" || questions) &&
            (r.screen.kind !== "roadmap" || roadmap) &&
            (r.screen.kind !== "meetings" || meetings) &&
            (r.screen.kind !== "local" || local > 0 || current === "local"),
        ).map(({ screen: s, label }) => {
          const on = current === s.kind;
          const counted = COUNTED[s.kind];
          const n = counts[s.kind];
          const count = counted && n != null && (n > 0 || counted.atZero) ? n : null;
          const unit = counted?.unit[count === 1 ? 0 : 1];
          return (
            <li key={s.kind} className="nav-row">
              <button type="button" className={`nav${on ? " on" : ""}`} aria-current={on ? "page" : undefined} onClick={() => go(s)}>
                <span className="nav-label">{label}</span>{" "}
                {count != null && ready && (
                  <span className={counted?.badge && count > 0 ? "n dl-nav__badge" : "n"}>
                    {count} <span className="sr-only">{unit}</span>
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
