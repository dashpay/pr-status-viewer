// "Ask the grader": the questions the decider put to the thread that graded
// the decision, each with the grader's replies under it, and the box to ask
// another. The grader helps the decider think; the answer to the decision
// stays the decider's.
//
// Questions and replies are comments in the decision's history that carry
// `detail.kind` (`question` or `reply`). A question is sent from this
// computer to the grading's thread in T3 Code, so asking is desktop only and
// needs "This computer carries out decisions" on. What was asked and replied
// is shown wherever the decision is read.

import { useId, useState, type FormEvent } from "react";
import type { DecisionView, Event, LogEntry } from "../types";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useDecisions } from "../state/store";
import { commentKind, commentText } from "./History";
import "./Questions.css";

/** One question, with the replies that came after it and before the next question. */
export interface Exchange {
  /** Null for a reply that has no question before it. */
  question: Event | null;
  replies: Event[];
}

/** The questions and replies in a history (oldest first), grouped by question. */
export function exchanges(entries: LogEntry[]): Exchange[] {
  const out: Exchange[] = [];
  for (const { event } of entries) {
    const kind = commentKind(event);
    if (kind === "question") out.push({ question: event, replies: [] });
    else if (kind === "reply") {
      const last = out[out.length - 1];
      if (last) last.replies.push(event);
      else out.push({ question: null, replies: [event] });
    }
  }
  return out;
}

const RUNNER_OFF = "Turn on “This computer carries out decisions” in the Decisions settings to ask.";

export function Questions({ view, entries, now, canAsk }: { view: DecisionView; entries: LogEntry[]; now: number; canAsk: boolean }) {
  const ask = useDecisions((s) => s.askFollowUp);
  const runner = useDecisions((s) => s.runner);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fieldId = useId();
  const d = view.decision;
  const grading = d.grading;
  const asked = exchanges(entries);
  if (asked.length === 0 && !canAsk) return null;

  const runnerOff = runner != null && !runner.enabled;
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!text.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await ask(d.id, text.trim());
      setText("");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="dl-section dl-questions" aria-labelledby="dl-questions-title">
      <h3 className="dl-section__title" id="dl-questions-title">
        Ask the grader
      </h3>
      {canAsk && grading && (
        <p className="dl-questions__about dim">
          {grading.model} answers in the thread that graded this decision, with the code it already read. It helps you work it out; the
          decision stays yours.
        </p>
      )}
      {asked.length > 0 && (
        <ol className="dl-questions__list">
          {asked.map((x, i) => (
            <li key={x.question?.id ?? x.replies[0]?.id ?? i} className="dl-questions__item">
              {x.question && (
                <div className="dl-questions__q">
                  <span className="dl-questions__meta">
                    <span className="dl-questions__who">{x.question.who.login}</span>
                    <span className="dim" title={exactLocal(x.question.at) ?? undefined}>
                      {" "}
                      · asked {relativeAgo(x.question.at, now)}
                    </span>
                  </span>
                  <span className="dl-questions__text selectable">{commentText(x.question)}</span>
                </div>
              )}
              {x.replies.map((reply) => (
                <div key={reply.id} className="dl-questions__a">
                  <span className="dl-questions__meta">
                    <span className="dl-questions__who">The grader</span>
                    {reply.who.thread && (
                      <span className="dim">
                        {" "}
                        in thread <span className="mono">{reply.who.thread}</span>
                      </span>
                    )}
                    <span className="dim" title={exactLocal(reply.at) ?? undefined}>
                      {" "}
                      · replied {relativeAgo(reply.at, now)}
                    </span>
                  </span>
                  <span className="dl-questions__text selectable">{commentText(reply)}</span>
                </div>
              ))}
              {x.replies.length === 0 && (
                <p className="dl-questions__waiting dim" role="status">
                  No reply yet. The grader is working on it in T3 Code; the reply appears here when it arrives.
                </p>
              )}
            </li>
          ))}
        </ol>
      )}
      {canAsk && !grading && <p className="dl-questions__none dim">The grader can be asked once it has graded this decision.</p>}
      {canAsk && grading && (
        <form className="dl-questions__form" onSubmit={(e) => void submit(e)}>
          <label className="sr-only" htmlFor={fieldId}>
            Your question for the grader
          </label>
          <textarea
            id={fieldId}
            className="input dl-questions__input"
            rows={2}
            placeholder="What would you like to know before you decide?"
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
          <button type="submit" className="btn" disabled={busy || runnerOff || !text.trim()}>
            {busy ? "Sending…" : "Ask"}
          </button>
          {runnerOff && <p className="dl-questions__hint dim">{RUNNER_OFF}</p>}
          {error && (
            <p className="dialog-error dl-questions__error" role="alert">
              {error}
            </p>
          )}
        </form>
      )}
    </section>
  );
}
