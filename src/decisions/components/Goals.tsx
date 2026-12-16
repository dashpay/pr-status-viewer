// Goals: what stands between the viewer and each roadmap epic and
// milestone. At the top, "Decide these first": the three open decisions that
// free the most. Then each goal with its pull requests (drawn as the lists
// draw them when the app has them), the decisions in its way, and the next
// step. All of it as the backend orders it.

import { useEffect, type ReactNode } from "react";
import { useDecisions } from "../state/store";
import type { DecisionView, Goal } from "../types";
import { useOpenDecision } from "../useNav";
import { useNow } from "../../lib/useNow";
import { DecisionRow } from "./DecisionRow";
import { EmptyLine, onRowKeys, Toolbar } from "./ListParts";
import { ExternalLink, PrLine } from "./PrLine";
import "./Goals.css";

const GOALS = { kind: "goals" } as const;

export function Goals() {
  const goals = useDecisions((s) => s.goals);
  const error = useDecisions((s) => s.goalsError);
  const loadGoals = useDecisions((s) => s.loadGoals);
  const load = useDecisions((s) => s.load);
  const views = useDecisions((s) => s.views);
  const open = useDecisions((s) => s.open);
  const openDecision = useOpenDecision();
  const now = useNow();

  useEffect(() => {
    void loadGoals();
  }, [loadGoals]);

  const find = (id: string): DecisionView | undefined => views[id] ?? open.find((v) => v.decision.id === id);
  // Decisions the lists do not hold (another person's, say) are read one by one.
  const wanted = goals ? [...goals.topDecisions, ...goals.goals.flatMap((g) => g.decisions)] : [];
  const missing = wanted.filter((id) => !find(id)).join(",");
  useEffect(() => {
    for (const id of missing.split(",").filter(Boolean)) void load(id);
  }, [missing, load]);

  const go = (id: string) => openDecision(id, GOALS);
  const rows = (ids: string[]) =>
    ids.map((id) => {
      const view = find(id);
      return view ? (
        <DecisionRow key={id} view={view} now={now} onOpen={go} />
      ) : (
        <p key={id} className="dl-goal__loading dim">
          <span className="mono">{id}</span> loading…
        </p>
      );
    });

  return (
    <section className="dl-screen" aria-label="Goals" onKeyDown={onRowKeys}>
      <Toolbar>
        <span className="dim">{goals ? `${goals.goals.length} ${goals.goals.length === 1 ? "goal" : "goals"}` : "Loading goals…"}</span>
      </Toolbar>
      {error && (
        <p className="dialog-error dl-goals__error" role="alert">
          {error}
        </p>
      )}
      {goals && goals.topDecisions.length > 0 && (
        <section className="dl-goals__first" aria-labelledby="dl-first-title">
          <h3 className="dl-goals__heading" id="dl-first-title">
            Decide these first
          </h3>
          <p className="dl-goals__hint dim">The open decisions that free the most.</p>
          <div>{rows(goals.topDecisions)}</div>
        </section>
      )}
      {goals && goals.goals.length === 0 && <EmptyLine>No epics or milestones are tracked yet.</EmptyLine>}
      {goals?.goals.map((goal) => <GoalCard key={goal.id} goal={goal} rows={rows} />)}
    </section>
  );
}

function GoalCard({ goal, rows }: { goal: Goal; rows(ids: string[]): ReactNode[] }) {
  const titleId = `dl-goal-${goal.id.replace(/[^A-Za-z0-9_-]/g, "-")}`;
  return (
    <section className="dl-goal" aria-labelledby={titleId}>
      <h3 className="dl-goal__head" id={titleId}>
        <span className="dl-goal__kind">{goal.kind === "epic" ? "Epic" : "Milestone"}</span>
        <ExternalLink href={goal.url}>{goal.title}</ExternalLink>
        <span className="dl-goal__repo dim">{goal.repo}</span>
        {goal.yours && <span className="dl-tag">Yours</span>}
      </h3>
      <p className="dl-goal__next">
        <span className="dl-goal__label">Next step</span> {goal.nextStep ?? "Nothing is waiting on you here."}
      </p>
      <div className="dl-goal__part">
        <h4 className="dl-goal__label">Decisions in its way</h4>
        {goal.decisions.length === 0 ? <p className="dim dl-goal__none">None.</p> : <div className="dl-goal__rows">{rows(goal.decisions)}</div>}
      </div>
      <div className="dl-goal__part">
        <h4 className="dl-goal__label">Pull requests</h4>
        {goal.pullRequests.length === 0 ? (
          <p className="dim dl-goal__none">None yet.</p>
        ) : (
          <div className="dl-goal__rows">
            {goal.pullRequests.map((pr) => (
              <PrLine key={`${pr.repo}#${pr.number}`} repo={pr.repo} number={pr.number} title={pr.title} state={pr.state} />
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
