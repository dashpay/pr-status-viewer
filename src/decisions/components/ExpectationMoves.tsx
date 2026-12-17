// "Your move" on an expectation's page: one button for each move the
// backend's view offers the viewer, in its order and with core's words. A
// move that carries nothing (agree, accept the date, confirm) is sent at
// once. One that carries text or a date opens a small form for just those
// fields; "Say why" can also name what it waited on, one of the
// sub-expectations or a decision.
//
// A move is sent with the version the page shows. When someone else moved
// first, the store reads the expectation again and the form says that it
// changed. Every problem the backend returns is shown next to the field it
// names.

import { useId, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { toDecisionsError } from "../api";
import { EXPECTATION_CHANGED_NOTICE, useDecisions } from "../state/store";
import type { Cause, ExpectationView, Move, MoveKind, Problem } from "../types";
import { MOVE_KIND_LABEL, dayText } from "../lib/expectationText";
import { parseLinkInput } from "../lib/linkInput";
import "./ActionDialogs.css";
import "./OptionFields.css";
import "./ExpectationMoves.css";

type TextField = "reason" | "question" | "text" | "note";

interface MoveForm {
  /** What the move does, in a sentence under the title. */
  description: string;
  /** The move carries a date. */
  date?: boolean;
  /** The move carries text: the field's name on the wire, its label, and whether it is needed. */
  text: { field: TextField; label: string; required: boolean };
  /** The move can name what it waited on. */
  cause?: boolean;
  /** It closes the expectation for good. */
  danger?: boolean;
}

/** The moves that open a form. The others are sent as they are. */
const FORMS: Partial<Record<MoveKind, MoveForm>> = {
  decline: {
    description: "Say why you do not agree. It stays declined unless it is asked again.",
    text: { field: "reason", label: "Reason", required: true },
  },
  ask: {
    description: "Ask before you answer. It comes back to you with the reply.",
    text: { field: "question", label: "Follow-up", required: true },
  },
  counter: {
    description: "Offer the date you can agree to. Whoever expects it accepts that date or keeps the one in force.",
    date: true,
    text: { field: "reason", label: "Reason", required: false },
  },
  answer: {
    description: "Reply to the follow-up. It then waits for an answer again.",
    text: { field: "text", label: "Reply", required: true },
  },
  hold: {
    description: "Keep the date in force instead of the one offered.",
    text: { field: "reason", label: "Reason", required: false },
  },
  propose: {
    description: "Ask again, with the date you now expect it by.",
    date: true,
    text: { field: "note", label: "Note", required: false },
  },
  deliver: {
    description: "Say it is done. Whoever expects it confirms that it was met.",
    text: { field: "note", label: "Note", required: false },
  },
  notYet: {
    description: "Say what is still missing. It is agreed again, for the same date.",
    text: { field: "reason", label: "Reason", required: true },
  },
  miss: {
    description: "Close it as not met. This cannot be undone. Whoever it was expected of can still say why.",
    text: { field: "note", label: "Note", required: false },
    danger: true,
  },
  explain: {
    description: "Say why it is late or was not met. It changes nothing else about it.",
    text: { field: "note", label: "Note", required: true },
    cause: true,
  },
  withdraw: {
    description: "Take it back. This cannot be undone.",
    text: { field: "reason", label: "Reason", required: false },
    danger: true,
  },
};

/** The move as it is sent: the kind with the fields it carries. Empty optional text is left out as null. */
export function buildMove(kind: MoveKind, fields: { text: string; due: string; because: Cause | null }): Move {
  const text = fields.text.trim();
  const optional = text || null;
  switch (kind) {
    case "agree":
    case "accept":
    case "confirm":
      return { move: kind };
    case "decline":
      return { move: "decline", reason: text };
    case "ask":
      return { move: "ask", question: text };
    case "counter":
      return { move: "counter", due: fields.due, reason: optional };
    case "answer":
      return { move: "answer", text };
    case "hold":
      return { move: "hold", reason: optional };
    case "propose":
      return { move: "propose", due: fields.due, note: optional };
    case "deliver":
      return { move: "deliver", note: optional };
    case "notYet":
      return { move: "notYet", reason: text };
    case "miss":
      return { move: "miss", note: optional };
    case "explain":
      return { move: "explain", note: text, because: fields.because };
    case "withdraw":
      return { move: "withdraw", reason: optional };
  }
}

export function YourMove({ view }: { view: ExpectationView }) {
  const moveExpectation = useDecisions((s) => s.moveExpectation);
  const [form, setForm] = useState<MoveKind | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const titleId = useId();
  const e = view.expectation;
  if (view.moves.length === 0) return null;

  const sendNow = async (kind: MoveKind) => {
    setBusy(true);
    setMessage(null);
    try {
      await moveExpectation(e.id, e.version, buildMove(kind, { text: "", due: "", because: null }));
    } catch (err) {
      const error = toDecisionsError(err);
      // The page already says that it changed.
      setMessage(error.code === "version_conflict" ? null : error.message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="dl-section ex-move" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Your move
      </h3>
      <div className="ex-move__buttons">
        {view.moves.map((kind, i) => {
          const opens = FORMS[kind] != null;
          const danger = FORMS[kind]?.danger;
          return (
            <button
              key={kind}
              type="button"
              className={danger ? "btn danger" : i === 0 ? "btn primary" : "btn"}
              disabled={busy}
              aria-haspopup={opens ? "dialog" : undefined}
              onClick={() => {
                setMessage(null);
                if (opens) setForm(kind);
                else void sendNow(kind);
              }}
            >
              {MOVE_KIND_LABEL[kind]}
            </button>
          );
        })}
      </div>
      {message && (
        <p className="dialog-error" role="alert">
          {message}
        </p>
      )}
      {form && <MoveDialog key={form} view={view} kind={form} onClose={() => setForm(null)} />}
    </section>
  );
}

function MoveDialog({ view, kind, onClose }: { view: ExpectationView; kind: MoveKind; onClose(): void }) {
  const moveExpectation = useDecisions((s) => s.moveExpectation);
  const form = FORMS[kind];
  const e = view.expectation;
  const [text, setText] = useState("");
  const [due, setDue] = useState("");
  // "", an expectation's id, or "decision".
  const [causeChoice, setCauseChoice] = useState("");
  const [decision, setDecision] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const base = useId();
  if (!form) return null;

  const id = (name: string) => `${base}-${name}`;
  const problemOf = (field: string) => problems.find((p) => p.field === field)?.message;
  const known = ["due", form.text.field, "because"];
  const others = problems.filter((p) => !known.includes(p.field));
  const problemLine = (field: string) =>
    problemOf(field) ? (
      <span className="dialog-error" id={`${id(field)}-problem`}>
        {problemOf(field)}
      </span>
    ) : null;
  const described = (field: string) => (problemOf(field) ? `${id(field)}-problem` : undefined);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    // What the move's own shape cannot carry is said here; every rule is the backend's.
    const local: Problem[] = [];
    if (form.date && !/^\d{4}-\d{2}-\d{2}$/.test(due)) local.push({ field: "due", message: "Choose a date." });
    let because: Cause | null = null;
    if (form.cause && causeChoice === "decision") {
      const target = parseLinkInput("decision", decision);
      if (typeof target === "string") local.push({ field: "because", message: target });
      else if (target.kind === "decision") because = { kind: "decision", decision: target.decision };
    } else if (form.cause && causeChoice) {
      because = { kind: "expectation", expectation: causeChoice };
    }
    setError(null);
    setProblems(local);
    if (local.length) return;
    setBusy(true);
    try {
      await moveExpectation(e.id, e.version, buildMove(kind, { text, due, because }));
      onClose();
    } catch (err) {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.code === "version_conflict" ? EXPECTATION_CHANGED_NOTICE : failed.problems.length ? null : failed.message);
      setBusy(false);
    }
  };

  const textField = form.text.field;
  return (
    <Dialog title={MOVE_KIND_LABEL[kind]} description={form.description} onClose={onClose} size="md">
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog ex-move-form">
          {form.date && (
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("due")}>
                Date
              </label>
              <input
                id={id("due")}
                className="input"
                type="date"
                value={due}
                aria-invalid={problemOf("due") ? true : undefined}
                aria-describedby={[`${id("due")}-hint`, described("due")].filter(Boolean).join(" ")}
                onChange={(event) => setDue(event.target.value)}
              />
              <span className="dl-field__hint dim" id={`${id("due")}-hint`}>
                The date in force is {dayText(e.due)}.
              </span>
              {problemLine("due")}
            </div>
          )}
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id(textField)}>
              {form.text.label} {!form.text.required && <span className="dim">(optional)</span>}
            </label>
            <textarea
              id={id(textField)}
              className="input dl-dialog__area"
              rows={3}
              value={text}
              aria-invalid={problemOf(textField) ? true : undefined}
              aria-describedby={described(textField)}
              onChange={(event) => setText(event.target.value)}
            />
            {problemLine(textField)}
          </div>
          {form.cause && (
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("because")}>
                What it waited on <span className="dim">(optional)</span>
              </label>
              <select
                id={id("because")}
                className="input dl-dialog__select"
                value={causeChoice}
                aria-invalid={problemOf("because") ? true : undefined}
                aria-describedby={causeChoice === "decision" ? undefined : described("because")}
                onChange={(event) => setCauseChoice(event.target.value)}
              >
                <option value="">Nothing in particular</option>
                {view.subExpectations.map((sub) => (
                  <option key={sub} value={sub}>
                    Sub-expectation {sub}
                  </option>
                ))}
                <option value="decision">A decision</option>
              </select>
              {causeChoice === "decision" && (
                <>
                  <label className="dialog-label" htmlFor={id("decision")}>
                    Decision
                  </label>
                  <input
                    id={id("decision")}
                    className="input mono"
                    autoComplete="off"
                    spellCheck={false}
                    placeholder="D-12"
                    value={decision}
                    aria-invalid={problemOf("because") ? true : undefined}
                    aria-describedby={described("because")}
                    onChange={(event) => setDecision(event.target.value)}
                  />
                </>
              )}
              {problemLine("because")}
            </div>
          )}
          {(error || others.length > 0) && (
            <div role="alert">
              {error && <p className="dialog-error">{error}</p>}
              {others.map((p, i) => (
                <p key={i} className="dialog-error">
                  {p.message}
                </p>
              ))}
            </div>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className={form.danger ? "btn danger" : "btn primary"} disabled={busy}>
            {busy ? "Sending…" : MOVE_KIND_LABEL[kind]}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
