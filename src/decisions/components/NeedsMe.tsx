// Needs me: the viewer's decisions waiting for them, in the backend's order,
// then their decisions that are not ready yet (draft or grading) and the
// deferred ones, each folded away.

import { useMemo } from "react";
import { useDecisions } from "../state/store";
import { useOpenDecision } from "../useNav";
import { NEEDS_ME } from "../nav";
import { countText, sameLogin } from "../lib/text";
import { useNow } from "../../lib/useNow";
import { DecisionRow } from "./DecisionRow";
import { EmptyLine, FoldSection, onRowKeys, Toolbar } from "./ListParts";

export function NeedsMe() {
  const needsMe = useDecisions((s) => s.needsMe);
  const open = useDecisions((s) => s.open);
  const me = useDecisions((s) => s.me?.login ?? null);
  const setDialog = useDecisions((s) => s.setDialog);
  // The web page's bar has its own "New decision" on every screen.
  const web = useDecisions((s) => s.mode === "web");
  const openDecision = useOpenDecision();
  const now = useNow();

  const mine = useMemo(() => open.filter((v) => sameLogin(v.decision.decider, me)), [open, me]);
  const notReady = mine.filter((v) => v.decision.status.state === "draft" || v.decision.status.state === "grading");
  const deferred = mine.filter((v) => v.decision.status.state === "deferred");
  const go = (id: string) => openDecision(id, NEEDS_ME);

  return (
    <section className="dl-screen" aria-label="Needs me" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          web ? undefined : (
            <button type="button" className="btn" onClick={() => setDialog({ kind: "new" })}>
              New decision
            </button>
          )
        }
      >
        <span className="dim">{needsMe.length === 0 ? "Nothing waiting" : `${countText(needsMe.length, "decision", "decisions")} waiting for you`}</span>
      </Toolbar>
      {needsMe.length === 0 ? (
        <EmptyLine>Nothing is waiting on you.</EmptyLine>
      ) : (
        <div role="list" aria-label="Decisions waiting for you">
          {needsMe.map((view) => (
            <div role="listitem" key={view.decision.id}>
              <DecisionRow view={view} now={now} onOpen={go} />
            </div>
          ))}
        </div>
      )}
      {notReady.length > 0 && (
        <FoldSection title="Grading" hint="Not ready yet" count={notReady.length}>
          {notReady.map((view) => (
            <DecisionRow key={view.decision.id} view={view} now={now} onOpen={go} showStatus />
          ))}
        </FoldSection>
      )}
      {deferred.length > 0 && (
        <FoldSection title="Deferred" count={deferred.length}>
          {deferred.map((view) => (
            <DecisionRow key={view.decision.id} view={view} now={now} onOpen={go} showStatus />
          ))}
        </FoldSection>
      )}
    </section>
  );
}
