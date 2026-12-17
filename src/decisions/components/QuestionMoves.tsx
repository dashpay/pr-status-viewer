// "Your move" on a question's page: exactly the moves the backend's view
// offers the viewer, in its order and with core's words.
//
// Answering: when the question offers answers to pick from, there is one
// button for each, sent at once with the note typed beside them, if any, and
// "Answer in your own words", which opens a small form. A question with no
// answers to pick from has the form alone. Once it is answered the button
// reads "Change the answer" and opens the same form. The other moves (ask
// back, reply, add context, withdraw) each open a form for their one text.
//
// A move is sent with the version the page shows. When someone else moved
// first, the store reads the question again and the form says that it
// changed. Every problem the backend returns is shown next to the field it
// names.

import { useId, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { toDecisionsError } from "../api";
import { QUESTION_CHANGED_NOTICE, useDecisions } from "../state/store";
import type { Problem, QuestionMove, QuestionMoveKind, QuestionView } from "../types";
import { OWN_WORDS_LABEL, questionMoveLabel } from "../lib/questionText";
import "./ActionDialogs.css";
import "./OptionFields.css";
import "./QuestionMoves.css";

type TextKind = Exclude<QuestionMoveKind, "answer">;

interface TextForm {
  /** What the move does, in a sentence under the title. */
  description: string;
  /** The field's name on the wire, its label, and whether it is needed. */
  field: "question" | "text" | "reason";
  label: string;
  required: boolean;
  /** It closes the question for good. */
  danger?: boolean;
}

const TEXT_FORMS: Record<TextKind, TextForm> = {
  askBack: {
    description: "Ask what you need to know before you answer. It comes back to you with the reply.",
    field: "question",
    label: "What you need to know",
    required: true,
  },
  clarify: {
    description: "Reply to what was asked back. It then waits for an answer again.",
    field: "text",
    label: "Reply",
    required: true,
  },
  addContext: {
    description: "Add something whoever is asked should know. It changes nothing else about the question.",
    field: "text",
    label: "Context",
    required: true,
  },
  withdraw: {
    description: "Take the question back. This cannot be undone.",
    field: "reason",
    label: "Reason",
    required: false,
    danger: true,
  },
};

/** A move that carries one text, as it is sent. Empty optional text is left out as null. */
export function buildTextMove(kind: TextKind, typed: string): QuestionMove {
  const text = typed.trim();
  switch (kind) {
    case "askBack":
      return { move: "askBack", question: text };
    case "clarify":
      return { move: "clarify", text };
    case "addContext":
      return { move: "addContext", text };
    case "withdraw":
      return { move: "withdraw", reason: text || null };
  }
}

/** An answer as it is sent: a choice, their own words, or a choice with a note. */
export function buildAnswer(choice: number | null, typed: string): QuestionMove {
  return { move: "answer", choice, text: typed.trim() || null };
}

type Open = { kind: "answer"; ownWords: boolean } | { kind: TextKind };

export function QuestionMoves({ view }: { view: QuestionView }) {
  const moveQuestion = useDecisions((s) => s.moveQuestion);
  const [open, setOpen] = useState<Open | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const titleId = useId();
  const noteId = useId();
  const q = view.question;
  if (view.moves.length === 0) return null;

  const answered = q.state.state === "answered";
  // One button per answer to pick, until there is an answer to change.
  const quick = view.moves.includes("answer") && !answered && q.choices.length > 0;

  const pick = async (choice: number) => {
    setBusy(true);
    setMessage(null);
    try {
      await moveQuestion(q.id, q.version, buildAnswer(choice, note));
      setNote("");
    } catch (err) {
      const error = toDecisionsError(err);
      // The page already says that it changed.
      setMessage(error.code === "version_conflict" ? null : (error.problems[0]?.message ?? error.message));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="dl-section qn-move" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Your move
      </h3>
      <div className="qn-move__buttons">
        {view.moves.map((kind, i) => {
          if (kind !== "answer") {
            return (
              <button
                key={kind}
                type="button"
                className={TEXT_FORMS[kind].danger ? "btn danger" : i === 0 ? "btn primary" : "btn"}
                disabled={busy}
                aria-haspopup="dialog"
                onClick={() => {
                  setMessage(null);
                  setOpen({ kind });
                }}
              >
                {questionMoveLabel(kind, q.state)}
              </button>
            );
          }
          if (!quick) {
            return (
              <button
                key={kind}
                type="button"
                className="btn primary"
                disabled={busy}
                aria-haspopup="dialog"
                onClick={() => {
                  setMessage(null);
                  setOpen({ kind: "answer", ownWords: false });
                }}
              >
                {questionMoveLabel(kind, q.state)}
              </button>
            );
          }
          return (
            <span key={kind} className="qn-move__choices" role="group" aria-label="Answers to pick from">
              {q.choices.map((choice, at) => (
                <button key={at} type="button" className="btn primary" disabled={busy} onClick={() => void pick(at)}>
                  {choice}
                </button>
              ))}
              <button
                type="button"
                className="btn"
                disabled={busy}
                aria-haspopup="dialog"
                onClick={() => {
                  setMessage(null);
                  setOpen({ kind: "answer", ownWords: true });
                }}
              >
                {OWN_WORDS_LABEL}
              </button>
            </span>
          );
        })}
      </div>
      {quick && (
        <div className="dl-field qn-move__note">
          <label className="dialog-label" htmlFor={noteId}>
            Note with your answer <span className="dim">(optional)</span>
          </label>
          <input id={noteId} className="input" value={note} disabled={busy} onChange={(event) => setNote(event.target.value)} />
        </div>
      )}
      {message && (
        <p className="dialog-error" role="alert">
          {message}
        </p>
      )}
      {open?.kind === "answer" && <AnswerDialog view={view} ownWords={open.ownWords} startNote={note} onClose={() => setOpen(null)} />}
      {open && open.kind !== "answer" && <TextDialog key={open.kind} view={view} kind={open.kind} onClose={() => setOpen(null)} />}
    </section>
  );
}

/** What a move's form shows of a failure: the problems by field, and one line for anything else. */
function useFailure() {
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  return {
    error,
    problems,
    clear: () => {
      setError(null);
      setProblems([]);
    },
    failed: (err: unknown) => {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.code === "version_conflict" ? QUESTION_CHANGED_NOTICE : failed.problems.length ? null : failed.message);
    },
  };
}

function AnswerDialog({ view, ownWords, startNote, onClose }: { view: QuestionView; ownWords: boolean; startNote: string; onClose(): void }) {
  const moveQuestion = useDecisions((s) => s.moveQuestion);
  const q = view.question;
  const current = q.state.state === "answered" ? q.state.answer : null;
  // "" for their own words, or the place of a choice.
  const [choice, setChoice] = useState(ownWords || current?.choice == null ? "" : String(current.choice));
  const [text, setText] = useState(current?.text ?? startNote);
  const [busy, setBusy] = useState(false);
  const failure = useFailure();
  const base = useId();
  const title = questionMoveLabel("answer", q.state);
  const picked = choice !== "";

  const id = (name: string) => `${base}-${name}`;
  const problemOf = (field: string) => failure.problems.find((p) => p.field === field)?.message;
  const others = failure.problems.filter((p) => p.field !== "choice" && p.field !== "text");

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    failure.clear();
    setBusy(true);
    try {
      await moveQuestion(q.id, q.version, buildAnswer(picked ? Number(choice) : null, text));
      onClose();
    } catch (err) {
      failure.failed(err);
      setBusy(false);
    }
  };

  return (
    <Dialog title={title} description={q.question} onClose={onClose} size="md">
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog qn-move-form">
          {q.choices.length > 0 && (
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("choice")}>
                Answer
              </label>
              <select
                id={id("choice")}
                className="input dl-dialog__select"
                value={choice}
                aria-invalid={problemOf("choice") ? true : undefined}
                aria-describedby={problemOf("choice") ? `${id("choice")}-problem` : undefined}
                onChange={(event) => setChoice(event.target.value)}
              >
                <option value="">In your own words</option>
                {q.choices.map((offered, at) => (
                  <option key={at} value={at}>
                    {offered}
                  </option>
                ))}
              </select>
              {problemOf("choice") && (
                <span className="dialog-error" id={`${id("choice")}-problem`}>
                  {problemOf("choice")}
                </span>
              )}
            </div>
          )}
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("text")}>
              {picked ? (
                <>
                  Note <span className="dim">(optional)</span>
                </>
              ) : (
                "Your answer"
              )}
            </label>
            <textarea
              id={id("text")}
              className="input dl-dialog__area"
              rows={3}
              value={text}
              aria-invalid={problemOf("text") ? true : undefined}
              aria-describedby={problemOf("text") ? `${id("text")}-problem` : undefined}
              onChange={(event) => setText(event.target.value)}
            />
            {problemOf("text") && (
              <span className="dialog-error" id={`${id("text")}-problem`}>
                {problemOf("text")}
              </span>
            )}
          </div>
          {(failure.error || others.length > 0) && (
            <div role="alert">
              {failure.error && <p className="dialog-error">{failure.error}</p>}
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
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Sending…" : title}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function TextDialog({ view, kind, onClose }: { view: QuestionView; kind: TextKind; onClose(): void }) {
  const moveQuestion = useDecisions((s) => s.moveQuestion);
  const form = TEXT_FORMS[kind];
  const q = view.question;
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const failure = useFailure();
  const fieldId = useId();
  const title = questionMoveLabel(kind, q.state);
  const problem = failure.problems.find((p) => p.field === form.field)?.message;
  const others = failure.problems.filter((p) => p.field !== form.field);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    failure.clear();
    setBusy(true);
    try {
      await moveQuestion(q.id, q.version, buildTextMove(kind, text));
      onClose();
    } catch (err) {
      failure.failed(err);
      setBusy(false);
    }
  };

  return (
    <Dialog title={title} description={form.description} onClose={onClose} size="md">
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog qn-move-form">
          <div className="dl-field">
            <label className="dialog-label" htmlFor={fieldId}>
              {form.label} {!form.required && <span className="dim">(optional)</span>}
            </label>
            <textarea
              id={fieldId}
              className="input dl-dialog__area"
              rows={3}
              value={text}
              aria-invalid={problem ? true : undefined}
              aria-describedby={problem ? `${fieldId}-problem` : undefined}
              onChange={(event) => setText(event.target.value)}
            />
            {problem && (
              <span className="dialog-error" id={`${fieldId}-problem`}>
                {problem}
              </span>
            )}
          </div>
          {(failure.error || others.length > 0) && (
            <div role="alert">
              {failure.error && <p className="dialog-error">{failure.error}</p>}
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
            {busy ? "Sending…" : title}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
