// What an answer runs, after it was recorded: each action in plain words and
// where it stands (waiting for you, waiting for a computer or a free pull
// request slot, running on a computer, done with its result, or failed with
// a retry). While any wait for confirmation, a bar offers to run them.

import { useState } from "react";
import type { ActionView } from "../types";
import { actionStatus, actionText, countText } from "../lib/text";
import { useDecisions } from "../state/store";
import { ExternalLink } from "./PrLine";
import "./ActionsPanel.css";

interface ActionsPanelProps {
  id: string;
  version: number;
  actions: ActionView[];
  /** The viewer is the decider: only they confirm. */
  canConfirm: boolean;
}

export function ActionsPanel({ id, version, actions, canConfirm }: ActionsPanelProps) {
  const confirmPlan = useDecisions((s) => s.confirmPlan);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const waiting = actions.filter((a) => a.action.state.state === "awaitingConfirmation");
  const failed = actions.some((a) => a.action.state.state === "failed");

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      await confirmPlan(id, version);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="dl-section dl-actions" aria-labelledby="dl-actions-title">
      <h3 className="dl-section__title" id="dl-actions-title">
        What the answer runs
      </h3>
      {waiting.length > 0 && (
        <div className="dl-actions__bar" role="status">
          <span>
            {countText(waiting.length, "action waits", "actions wait")} for you to confirm. Nothing runs until you do.
          </span>
          {canConfirm && (
            <button type="button" className="btn primary" disabled={busy} onClick={() => void run()}>
              {busy ? "Starting…" : "Run the planned actions"}
            </button>
          )}
        </div>
      )}
      <ul className="dl-actions__list">
        {actions.map((view) => {
          const status = actionStatus(view);
          return (
            <li key={view.action.id} className={`dl-action ${status.tone}`}>
              <span className="dl-action__what selectable">{actionText(view.action.kind)}</span>
              <span className="dl-action__state">
                {status.tone === "run" && <span className="dl-action__dot" aria-hidden="true" />}
                {status.text}
                {status.tone === "done" && status.mono && <span className="mono selectable"> {status.mono}</span>}
                {status.tone === "done" && status.link && (
                  <>
                    {" "}
                    <ExternalLink href={status.link.url}>{status.link.label}</ExternalLink>
                  </>
                )}
                {status.tone === "fail" && canConfirm && (
                  <button type="button" className="btn dl-action__retry" disabled={busy} onClick={() => void run()}>
                    Retry
                  </button>
                )}
              </span>
            </li>
          );
        })}
      </ul>
      {failed && !canConfirm && <p className="dl-actions__note dim">Only the decider can retry a failed action.</p>}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
