// "On this computer", under the Meetings list in the desktop app: the
// meetings whose text is on this computer before a thread drafts them, each
// with where it stands in words, why it waits or why its drafting failed, when
// its text is deleted at the latest, "Draft it" for a meeting read from
// Google Meet (no thread sees text the person did not choose before they say
// so), and "Delete now". Read again every ten seconds while it shows.

import { useEffect, useId, useState } from "react";
import { toDecisionsError } from "../api";
import { MEETING_QUEUE_POLL_MS, useDecisions } from "../state/store";
import { MEETING_QUEUE_STATE_LABEL, MEETING_SOURCE_LABEL } from "../lib/meetingText";
import { exactLocal } from "../../lib/format";
import { ListHead } from "./ListParts";
import "./MeetingQueue.css";

export function MeetingQueue() {
  const queue = useDecisions((s) => s.meetingQueue);
  const load = useDecisions((s) => s.loadMeetingQueue);
  const forget = useDecisions((s) => s.forgetMeeting);
  const draft = useDecisions((s) => s.draftMeeting);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const titleId = useId();

  useEffect(() => {
    void load();
    const timer = setInterval(() => void load(), MEETING_QUEUE_POLL_MS);
    return () => clearInterval(timer);
  }, [load]);

  const act = async (id: string, action: (id: string) => Promise<void>) => {
    setBusy(id);
    setError(null);
    try {
      await action(id);
    } catch (e) {
      setError(toDecisionsError(e).message);
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="mt-queue" aria-labelledby={titleId}>
      <ListHead id={titleId} title="On this computer" count={queue.entries.length} />
      <p className="mt-queue__about dim">
        The text of these meetings is only on this computer. It is deleted once a thread has drafted it, or 24 hours after it arrived. Only the
        drafts, each with the words it came from, go to the team's service, where only you see them.
      </p>
      {!queue.loaded ? (
        <p className="mt-queue__empty dim" role="status">
          Loading the meetings on this computer…
        </p>
      ) : queue.error ? (
        <p className="mt-queue__empty dim" role="status">
          {queue.error}
        </p>
      ) : queue.entries.length === 0 ? (
        <p className="mt-queue__empty dim" role="status">
          No meeting's text is on this computer.
        </p>
      ) : (
        <ul className="mt-queue__list">
          {queue.entries.map((entry) => (
            <li key={entry.id} className="mt-queue__entry" data-mq={entry.id}>
              <div className="mt-queue__main">
                <span className="mt-queue__title">{entry.title}</span>{" "}
                <span className={`pill mt-qstate ${entry.state}`}>{MEETING_QUEUE_STATE_LABEL[entry.state]}</span>
              </div>
              <p className="mt-queue__sub dim">
                Held {exactLocal(entry.heldAt) ?? entry.heldAt} · {MEETING_SOURCE_LABEL[entry.source]} · {entry.chars.toLocaleString("en-US")}{" "}
                characters · Deleted from this computer by {exactLocal(entry.forgetAt) ?? entry.forgetAt} at the latest
              </p>
              {entry.reason && <p className="mt-queue__reason">{entry.reason}</p>}
              <div className="mt-queue__actions">
                {entry.needsApproval && (
                  <button
                    type="button"
                    className="btn primary"
                    aria-label={`Draft it: ${entry.title}`}
                    disabled={busy === entry.id}
                    onClick={() => void act(entry.id, draft)}
                  >
                    Draft it
                  </button>
                )}
                <button
                  type="button"
                  className="btn mt-queue__delete"
                  aria-label={`Delete now: ${entry.title}`}
                  disabled={busy === entry.id}
                  onClick={() => void act(entry.id, forget)}
                >
                  {busy === entry.id ? "Working…" : "Delete now"}
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {error && (
        <p className="dialog-error mt-queue__error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
