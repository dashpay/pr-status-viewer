// Only on this Mac: the viewer's open local decisions, each with who can read
// it from now on. Nothing is chosen to begin with and nothing is sent until
// the person confirms. Then the store moves them one after the other through
// the same step as on a decision's page, each with a result of its own.

import { useMemo, useState } from "react";
import { useDecisions } from "../state/store";
import { useOpenDecision } from "../useNav";
import { LOCAL } from "../nav";
import { countText, READERS_TEXT } from "../lib/text";
import { MOVE_CHOICES, movableLocal } from "../lib/localDecisions";
import type { DecisionView, Visibility } from "../types";
import { Dialog } from "../../components/ui/Dialog";
import { useNow } from "../../lib/useNow";
import { DecisionRow } from "./DecisionRow";
import { EmptyLine, ListHead, onRowKeys, Toolbar } from "./ListParts";
import { MoveWarnings } from "./MoveWarnings";
import "./LocalDecisions.css";

interface Chosen {
  view: DecisionView;
  to: Visibility;
}

export function LocalDecisions() {
  const open = useDecisions((s) => s.open);
  const me = useDecisions((s) => s.me?.login ?? null);
  const connected = useDecisions((s) => s.connection?.state === "connected");
  const { choices, moving, moved, failed, stopped } = useDecisions((s) => s.localMoves);
  const choose = useDecisions((s) => s.chooseLocal);
  const moveLocal = useDecisions((s) => s.moveLocal);
  const openDecision = useOpenDecision();
  const now = useNow();
  // What the person is asked to confirm, as it was when they pressed "Move".
  const [confirming, setConfirming] = useState<Chosen[] | null>(null);

  const rows = useMemo(() => {
    const gone = new Set(moved.map((m) => m.from));
    return movableLocal(open, me).filter((v) => !gone.has(v.decision.id));
  }, [open, me, moved]);
  const chosen: Chosen[] = rows.flatMap((view) => {
    const to = choices[view.decision.id] ?? "local";
    return to === "local" ? [] : [{ view, to }];
  });
  const busy = moving !== null;
  const go = (id: string) => openDecision(id, LOCAL);
  const chooseAll = (to: Visibility) =>
    choose(
      rows.map((v) => v.decision.id),
      to,
    );

  return (
    <section className="dl-screen" aria-label="Only on this Mac" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          rows.length > 0 && (
            <button type="button" className="btn primary" disabled={busy || !connected || chosen.length === 0} onClick={() => setConfirming(chosen)}>
              {busy ? `Moving ${moving}…` : chosen.length === 0 ? "Move…" : `Move ${countText(chosen.length, "decision", "decisions")}…`}
            </button>
          )
        }
      >
        <span className="dim">{rows.length === 0 ? "Nothing open" : `${countText(rows.length, "open decision", "open decisions")} of yours`}</span>
        {rows.length > 1 && (
          <>
            <button type="button" className="btn" disabled={busy} onClick={() => chooseAll("restricted")}>
              Set all to restricted
            </button>
            {chosen.length > 0 && (
              <button type="button" className="btn ghost" disabled={busy} onClick={() => chooseAll("local")}>
                Clear
              </button>
            )}
          </>
        )}
      </Toolbar>
      {rows.length > 0 && (
        <p className="ld-about dim">
          These are kept on this Mac and nowhere else. Choose who can read each one from now on: nothing is sent until you confirm. Answered decisions stay
          here.
          {!connected && " Moving needs the team's decisions service, which is not connected."}
        </p>
      )}
      {stopped && (
        <p className="ld-stopped" role="alert">
          {stopped}
        </p>
      )}
      {moved.length > 0 && (
        <>
          <ListHead id="ld-moved" title="Moved just now" count={moved.length} />
          <ul className="ld-moved" aria-labelledby="ld-moved">
            {moved.map((m) => (
              <li key={m.from}>
                <span>
                  <span className="mono">{m.from}</span> is <span className="mono">{m.to}</span> now.
                </span>
                <button type="button" className="btn" onClick={() => go(m.to)}>
                  Open {m.to}
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      {rows.length === 0 ? (
        <EmptyLine>None of your open decisions is only on this Mac.</EmptyLine>
      ) : (
        <div role="list" aria-label="Open decisions only on this Mac">
          {rows.map((view) => {
            const { id } = view.decision;
            const to = choices[id] ?? "local";
            return (
              <div role="listitem" key={id} className="ld-item">
                <DecisionRow view={view} now={now} onOpen={go} showStatus={view.decision.status.state !== "needsYou"} />
                <div className="ld-item__choose">
                  <div className="seg ld-item__seg" role="group" aria-label={`Who can read ${id} from now on`}>
                    {MOVE_CHOICES.map((choice) => (
                      <button
                        key={choice.to}
                        type="button"
                        aria-pressed={to === choice.to}
                        disabled={busy}
                        onClick={() => choose([id], choice.to)}
                      >
                        {choice.label}
                      </button>
                    ))}
                  </div>
                  {moving === id && (
                    <span className="dim" role="status">
                      Moving…
                    </span>
                  )}
                  {failed[id] && (
                    <span className="ld-item__failed" role="alert">
                      Not finished: {failed[id]} You can move it again: it is never filed twice.
                    </span>
                  )}
                  {to !== "local" && <MoveWarnings decision={view.decision} to={to} />}
                </div>
              </div>
            );
          })}
        </div>
      )}
      {confirming && <ConfirmMove items={confirming} onClose={() => setConfirming(null)} onConfirm={() => {
            setConfirming(null);
            void moveLocal(confirming.map(({ view: { decision }, to }) => ({ id: decision.id, version: decision.version, to })));
          }} />}
    </section>
  );
}

/** Says plainly who will be able to read what, before anything is sent. */
function ConfirmMove({ items, onClose, onConfirm }: { items: Chosen[]; onClose(): void; onConfirm(): void }) {
  const team = items.filter((i) => i.to === "team");
  const restricted = items.filter((i) => i.to === "restricted");
  const part = (title: string, to: Visibility, list: Chosen[]) =>
    list.length > 0 && (
      <section className="ld-confirm__part">
        <h3 className="ld-confirm__title">{title}</h3>
        <p className="ld-confirm__hint dim">{to === "team" ? READERS_TEXT.team.hint : "Never commented on GitHub."}</p>
        <ul className="ld-confirm__list">
          {list.map(({ view: { decision } }) => (
            <li key={decision.id}>
              <span className="mono dim">{decision.id}</span> {decision.question}
              {to === "team" && <MoveWarnings decision={decision} to={to} />}
            </li>
          ))}
        </ul>
      </section>
    );
  return (
    <Dialog
      title={`Move ${countText(items.length, "decision", "decisions")} off this Mac?`}
      description="Each gets a new number, and the old one says which. Gradings, comments and history stay on this Mac. It cannot be taken back: whoever can read one may keep what they read."
      onClose={onClose}
      size="lg"
    >
      <div className="dialog-body ld-confirm">
        {part("Everyone on the team can read", "team", team)}
        {part("DCG team members, you and whoever filed it can read", "restricted", restricted)}
      </div>
      <div className="dialog-actions">
        <button type="button" className="btn" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className={team.length > 0 ? "btn danger" : "btn primary"} onClick={onConfirm}>
          Move {countText(items.length, "decision", "decisions")}
        </button>
      </div>
    </Dialog>
  );
}
