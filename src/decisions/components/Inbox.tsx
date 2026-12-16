// The inbox: decisions a sweeper found written as prose at the end of a
// thread's turn. Each shows the quote it was found in, the thread, and the
// proposed question and options. "File it" opens the new-decision form with
// the proposal filled in; "Dismiss" asks for a short reason, kept as
// guidance for the next sweep.

import { useState } from "react";
import type { InboxDraft } from "../types";
import { useDecisions } from "../state/store";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useNow } from "../../lib/useNow";
import { Dialog } from "../../components/ui/Dialog";
import { countText } from "../lib/text";
import { EmptyLine, Toolbar } from "./ListParts";
import { ReasonChoices } from "./ActionDialogs";
import "./Inbox.css";

export const DISMISS_REASONS = ["Not a decision", "Already decided", "Duplicate"];

export function Inbox() {
  const drafts = useDecisions((s) => s.inbox);
  const setDialog = useDecisions((s) => s.setDialog);
  const now = useNow();
  const [dismissing, setDismissing] = useState<InboxDraft | null>(null);
  return (
    <section className="dl-screen" aria-label="Inbox">
      <Toolbar>
        <span className="dim">
          {drafts.length === 0 ? "No drafts" : `${countText(drafts.length, "draft", "drafts")} found in threads`}
        </span>
      </Toolbar>
      {drafts.length === 0 ? (
        <EmptyLine>Nothing to look at. Drafts appear here when a sweep finds a decision written as prose.</EmptyLine>
      ) : (
        <ul className="dl-inbox">
          {drafts.map((draft) => (
            <li key={draft.id} className="dl-draft">
              <blockquote className="dl-draft__quote selectable">{draft.quote}</blockquote>
              <p className="dl-draft__source dim">
                Found in thread <span className="mono selectable">{draft.sourceThread}</span>{" "}
                <span title={exactLocal(draft.foundAt) ?? undefined}>{relativeAgo(draft.foundAt, now)}</span>
              </p>
              <p className="dl-draft__question">{draft.filing.question || "No question proposed"}</p>
              {draft.filing.options.length > 0 && (
                <ul className="dl-draft__options" aria-label="Proposed options">
                  {draft.filing.options.map((o) => (
                    <li key={o.id}>
                      <span className="mono">{o.id}</span> {o.title}
                    </li>
                  ))}
                </ul>
              )}
              <div className="dl-draft__actions">
                <button type="button" className="btn primary" onClick={() => setDialog({ kind: "new", draft })}>
                  File it
                </button>
                <button type="button" className="btn" onClick={() => setDismissing(draft)}>
                  Dismiss
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {dismissing && <DismissDialog draft={dismissing} onClose={() => setDismissing(null)} />}
    </section>
  );
}

function DismissDialog({ draft, onClose }: { draft: InboxDraft; onClose(): void }) {
  const dismiss = useDecisions((s) => s.dismissDraft);
  const [choice, setChoice] = useState(DISMISS_REASONS[0]);
  const [other, setOther] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const reason = choice === "other" ? other.trim() : choice;
  const submit = async () => {
    if (!reason) return;
    setBusy(true);
    setError(null);
    try {
      await dismiss(draft, reason);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <Dialog title="Dismiss this draft?" description={draft.filing.question} onClose={onClose} size="sm">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <div className="dialog-body">
          <ReasonChoices name="dl-dismiss" reasons={DISMISS_REASONS} choice={choice} onChoice={setChoice} other={other} onOther={setOther} />
          {error && (
            <p className="dialog-error" role="alert">
              {error}
            </p>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy || !reason}>
            {busy ? "Dismissing…" : "Dismiss"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
