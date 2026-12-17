// A decision's history, oldest first and newest last, with comments among
// the changes, and the box to add a comment. A question to the grader and
// its reply are one line each here: their text is under "Ask the grader".

import { useId, useState, type FormEvent } from "react";
import type { CommentKind, Event, LogEntry } from "../types";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useDecisions } from "../state/store";
import "./History.css";

/** A comment's whole text: core keeps it as `detail.text`; the summary may be cut. */
export function commentText(event: Event): string {
  const detail = event.detail as { text?: unknown } | null;
  return detail && typeof detail.text === "string" ? detail.text : event.summary;
}

/** What a comment is: core keeps `detail.kind` for a question and a reply, and nothing for a note. */
export function commentKind(event: Event): CommentKind | null {
  if (event.kind !== "commented") return null;
  const detail = event.detail as { kind?: unknown } | null;
  return detail?.kind === "question" || detail?.kind === "reply" ? detail.kind : "note";
}

export function History({ id, entries, now, canComment }: { id: string; entries: LogEntry[]; now: number; canComment: boolean }) {
  const comment = useDecisions((s) => s.comment);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fieldId = useId();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!text.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await comment(id, text.trim());
      setText("");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="dl-section dl-history" aria-labelledby="dl-history-title">
      <h3 className="dl-section__title" id="dl-history-title">
        History
      </h3>
      {entries.length === 0 ? (
        <p className="dim dl-history__none">Nothing yet.</p>
      ) : (
        <ol className="dl-history__list">
          {entries.map(({ event }) => {
            const kind = commentKind(event);
            return (
              <li key={event.id} className={`dl-history__item${kind === "note" ? " comment" : ""}`}>
                <span className="dl-history__meta">
                  <span className="dl-history__who">{event.who.login}</span>
                  {event.who.thread && <span className="dim"> through thread <span className="mono">{event.who.thread}</span></span>}
                  <span className="dim" title={exactLocal(event.at) ?? undefined}>
                    {" "}
                    · {kind === "note" ? "commented " : ""}
                    {relativeAgo(event.at, now)}
                  </span>
                </span>
                <span className="dl-history__text selectable">
                  {kind === "note"
                    ? commentText(event)
                    : kind === "question"
                      ? "Asked the grader a question."
                      : kind === "reply"
                        ? "Replied to a question, as the grader."
                        : event.summary}
                </span>
              </li>
            );
          })}
        </ol>
      )}
      {canComment && (
        <form className="dl-history__form" onSubmit={(e) => void submit(e)}>
          <label className="sr-only" htmlFor={fieldId}>
            Comment
          </label>
          <textarea
            id={fieldId}
            className="input dl-history__input"
            rows={2}
            placeholder="Add a comment for the team"
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
          <button type="submit" className="btn" disabled={busy || !text.trim()}>
            {busy ? "Posting…" : "Comment"}
          </button>
          {error && (
            <p className="dialog-error dl-history__error" role="alert">
              {error}
            </p>
          )}
        </form>
      )}
    </section>
  );
}
