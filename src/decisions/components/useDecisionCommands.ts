// The Decisions area's entries in the command palette: go to each view, new
// decision, decide the top one, settings. None where the area is not wired in.

import { useApp } from "../../state/store";
import { useDecisions } from "../state/store";
import { useIsPhone } from "../../lib/layout";
import { movableLocal } from "../lib/localDecisions";
import { EXPECTATIONS, LOCAL, MEETINGS, NEEDS_ME, QUESTIONS, ROADMAP } from "../nav";

export interface DecisionCommand {
  key: string;
  label: string;
  hint: string;
  run(): void;
}

export function useDecisionCommands(): DecisionCommand[] {
  const enabled = useDecisions((s) => s.enabled && s.mode === "app");
  const expectations = useDecisions((s) => s.features.expectations);
  const questions = useDecisions((s) => s.features.questions);
  const roadmap = useDecisions((s) => s.features.roadmap);
  const meetings = useDecisions((s) => s.features.meetings);
  const bringIn = useDecisions((s) => s.features.bringInMeeting);
  const isPhone = useIsPhone();
  const top = useDecisions((s) => s.needsMe[0]);
  const inbox = useDecisions((s) => s.inbox.length);
  const local = useDecisions((s) => s.features.local && !isPhone && movableLocal(s.open, s.me?.login ?? null).length > 0);
  const setDialog = useDecisions((s) => s.setDialog);
  const go = useApp((s) => s.setDecisionScreen);
  if (!enabled) return [];
  const commands: DecisionCommand[] = [
    { key: "decisions:needsMe", label: "Go to Decisions: Needs me", hint: "Decisions", run: () => go(NEEDS_ME) },
    ...(expectations
      ? [{ key: "decisions:expectations", label: "Go to Decisions: Expectations", hint: "Decisions", run: () => go(EXPECTATIONS) }]
      : []),
    ...(questions ? [{ key: "decisions:questions", label: "Go to Decisions: Questions", hint: "Decisions", run: () => go(QUESTIONS) }] : []),
    ...(roadmap ? [{ key: "decisions:roadmap", label: "Go to Decisions: Roadmap", hint: "Decisions", run: () => go(ROADMAP) }] : []),
    ...(meetings ? [{ key: "decisions:meetings", label: "Go to Decisions: Meetings", hint: "Decisions", run: () => go(MEETINGS) }] : []),
    ...(roadmap ? [{ key: "decisions:goals", label: "Go to Decisions: Goals", hint: "Decisions", run: () => go({ kind: "goals" }) }] : []),
    { key: "decisions:log", label: "Go to Decisions: Team log", hint: "Decisions", run: () => go({ kind: "log" }) },
    {
      key: "decisions:inbox",
      label: inbox > 0 ? `Go to Decisions: Inbox (${inbox})` : "Go to Decisions: Inbox",
      hint: "Decisions",
      run: () => go({ kind: "inbox" }),
    },
    ...(local ? [{ key: "decisions:local", label: "Move decisions off this Mac…", hint: "Decisions", run: () => go(LOCAL) }] : []),
    { key: "decisions:new", label: "New decision…", hint: "Decisions", run: () => setDialog({ kind: "new" }) },
    ...(expectations
      ? [{ key: "decisions:newExpectation", label: "New expectation…", hint: "Decisions", run: () => setDialog({ kind: "newExpectation" }) }]
      : []),
    ...(questions
      ? [{ key: "decisions:askQuestion", label: "Ask a question…", hint: "Decisions", run: () => setDialog({ kind: "askQuestion" }) }]
      : []),
    ...(roadmap ? [{ key: "decisions:newEpic", label: "New epic…", hint: "Decisions", run: () => setDialog({ kind: "newEpic" }) }] : []),
    ...(bringIn && !isPhone
      ? [{ key: "decisions:bringInMeeting", label: "Bring in a meeting…", hint: "Decisions", run: () => setDialog({ kind: "bringInMeeting" }) }]
      : []),
  ];
  if (top) {
    commands.push({
      key: "decisions:top",
      label: `Decide the top one: ${top.decision.question}`,
      hint: top.decision.id,
      run: () => go({ kind: "decision", id: top.decision.id, back: NEEDS_ME }),
    });
  }
  commands.push({ key: "decisions:settings", label: "Decisions settings…", hint: "Decisions", run: () => setDialog({ kind: "settings" }) });
  return commands;
}
