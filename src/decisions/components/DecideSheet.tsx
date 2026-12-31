// Deciding: one sheet, two steps. First the answer (an option or the
// decider's own words), an optional note, and the backend's preview of what
// the answer runs ("Choosing B messages 1 thread and starts 2 new threads."),
// each action in plain words. "Record this answer" records it; nothing runs
// yet. Then the same sheet shows the planned actions with "Run these now"
// (confirm once) and "Not now" (they wait; the page offers them again).
//
// A decision marked "cannot be undone" asks for the option's id (or the word
// "decide" for an answer in the decider's words) to be typed before it records.
//
// "Not sure, trusting AI grading" is a third kind of answer: the decider
// checked a little and goes with the grader. It records the option the grader
// picked, marked as such (`Outcome::trustedGrading`), and is offered only when
// the decision has a grading whose pick is still one of its options.

import { useEffect, useId, useState, type FormEvent } from "react";
import type { Answer, DecisionView, PlanResponse, RecordOutcomeResponse } from "../types";
import { Dialog } from "../../components/ui/Dialog";
import { hasCode } from "../api";
import { CHANGED_NOTICE, useDecisions } from "../state/store";
import { CONFIDENCE_LABEL, TRUSTED_GRADING_LABEL, actionText, answerText, gradedPick, letterOf } from "../lib/text";
import "./DecideSheet.css";

export type DecideStart = { kind: "option"; option: string } | { kind: "other" };

/** The word to type for an answer in the decider's own words, on a decision that cannot be undone. */
export const CONFIRM_WORD = "decide";

// The two choices that are not an option. An option's id has no space, so neither can be one.
const OTHER = "another answer";
const TRUST = "trusting grading";

export function DecideSheet({ view, start, onClose }: { view: DecisionView; start: DecideStart; onClose(): void }) {
  const d = view.decision;
  const previewPlan = useDecisions((s) => s.previewPlan);
  const recordOutcome = useDecisions((s) => s.recordOutcome);
  const confirmPlan = useDecisions((s) => s.confirmPlan);
  const latestVersion = useDecisions((s) => s.views[d.id]?.decision.version ?? d.version);

  // The version the decider is looking at; a newer one is a conflict to tell them about.
  const [version, setVersion] = useState(d.version);
  const [choice, setChoice] = useState<string>(start.kind === "option" ? start.option : OTHER);
  const [otherText, setOtherText] = useState("");
  const [note, setNote] = useState("");
  const [typed, setTyped] = useState("");
  const [preview, setPreview] = useState<PlanResponse | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [recorded, setRecorded] = useState<RecordOutcomeResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [changed, setChanged] = useState(false);
  const noteId = useId();
  const otherId = useId();
  const typedId = useId();
  const typedHint = useId();
  const trustHint = useId();

  // What trusting the grading would record. null when there is nothing to go with.
  const graded = gradedPick(d);
  const isOther = choice === OTHER;
  // If the pick goes away while the sheet is open, the choice stays and cannot be recorded.
  const isTrust = choice === TRUST;
  const option = isTrust ? (graded?.id ?? null) : isOther ? null : choice;
  const hasText = otherText.trim() !== "";
  const answer: Answer | null = isOther ? { kind: "other", text: otherText.trim() } : option ? { kind: "option", option } : null;
  const word = option ?? CONFIRM_WORD;
  const typedOk = !d.cannotBeUndone || typed.trim().toLowerCase() === word.toLowerCase();
  const canRecord = !busy && typedOk && answer !== null && (!isOther || hasText);

  // The plan depends on which answer, not on its words: ask again when that changes.
  useEffect(() => {
    if (recorded) return;
    if (isOther ? !hasText : option === null) {
      setPreview(null);
      setPreviewError(null);
      return;
    }
    let live = true;
    setPreview(null);
    setPreviewError(null);
    previewPlan(d.id, option === null ? { kind: "other", text: otherText.trim() } : { kind: "option", option }, null)
      .then((p) => live && setPreview(p))
      .catch((e: unknown) => live && setPreviewError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
    // The words of an answer do not change what it runs, only whether there are any.
    // Trusting the grading runs what its option runs.
  }, [d.id, option, isOther, hasText, recorded, previewPlan]);

  const record = async (e: FormEvent) => {
    e.preventDefault();
    if (!canRecord || !answer) return;
    setBusy(true);
    setError(null);
    setChanged(false);
    try {
      setRecorded(await recordOutcome(d.id, version, answer, note.trim() || null, isTrust));
    } catch (err) {
      if (hasCode(err, "version_conflict")) {
        setChanged(true);
        setVersion(latestVersion);
      } else {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      setBusy(false);
    }
  };

  // After a conflict the store reads the decision again; decide against what is shown now.
  useEffect(() => {
    if (changed) setVersion(latestVersion);
  }, [changed, latestVersion]);

  const runNow = async () => {
    if (!recorded) return;
    setBusy(true);
    setError(null);
    try {
      await confirmPlan(d.id, recorded.decision.decision.version);
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setBusy(false);
    }
  };

  if (recorded) {
    const actions = recorded.actions;
    // A register from before this choice records the answer and drops the mark.
    const markLost = isTrust && recorded.decision.decision.outcome?.trustedGrading !== true;
    return (
      <Dialog title="Answer recorded" description={recorded.summary} onClose={onClose} size="lg">
        <div className="dialog-body dl-decide">
          {markLost && (
            <p className="dl-decide__changed" role="alert">
              The answer was recorded, but not as “{TRUSTED_GRADING_LABEL}”: this register is from before that choice. Say so in a comment if it matters.
            </p>
          )}
          {actions.length === 0 ? (
            <p className="dl-decide__text">Nothing runs for this answer.</p>
          ) : (
            <>
              <p className="dl-decide__text">
                These wait for you to confirm. A computer with "This computer carries out decisions" on runs them once you do.
              </p>
              <ol className="dl-decide__plan" aria-label="Planned actions">
                {actions.map((a) => (
                  <li key={a.id} className="selectable">
                    {actionText(a.kind)}
                  </li>
                ))}
              </ol>
            </>
          )}
          {error && (
            <p className="dialog-error" role="alert">
              {error}
            </p>
          )}
        </div>
        <div className="dialog-actions">
          {actions.length === 0 ? (
            <button type="button" className="btn primary" onClick={onClose}>
              Done
            </button>
          ) : (
            <>
              <button type="button" className="btn" disabled={busy} onClick={onClose}>
                Not now
              </button>
              <button type="button" className="btn primary" disabled={busy} onClick={() => void runNow()}>
                {busy ? "Starting…" : "Run these now"}
              </button>
            </>
          )}
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog title="Decide" description={d.question} onClose={onClose} size="lg">
      <form className="dl-decide-form" onSubmit={(e) => void record(e)}>
        <div className="dialog-body dl-decide">
          {changed && (
            <p className="dl-decide__changed" role="alert">
              {CHANGED_NOTICE} Check it, then record your answer again.
            </p>
          )}
          <fieldset className="dl-decide__choices">
            <legend className="dialog-label">Your answer</legend>
            {d.options.map((o) => (
              <label key={o.id} className="dl-decide__choice">
                <input type="radio" name="dl-answer" value={o.id} checked={choice === o.id} onChange={() => setChoice(o.id)} />
                <span>
                  <span className="mono">{o.id}</span> {o.title}
                </span>
              </label>
            ))}
            <label className="dl-decide__choice">
              <input
                type="radio"
                name="dl-answer"
                value="trust"
                checked={isTrust}
                disabled={!graded && !isTrust}
                aria-describedby={trustHint}
                onChange={() => setChoice(TRUST)}
              />
              <span>{TRUSTED_GRADING_LABEL}</span>
            </label>
            <p className="dl-decide__hint dim" id={trustHint}>
              {graded && d.grading ? (
                <>
                  Records the grader's pick, {answerText({ kind: "option", option: graded.id }, d)}
                  {letterOf(view, graded.id) ? ` (grade ${letterOf(view, graded.id)}, ${CONFIDENCE_LABEL[d.grading.report.confidence].toLowerCase()})` : ""}, and says
                  that you went with the grading.
                  {view.stale.length > 0 && <strong className="dl-decide__stale"> The grading may be out of date.</strong>}
                </>
              ) : d.grading ? (
                `The grader picked option ${d.grading.report.pick.option}, which the decision no longer has. Ask for a new grading to use this.`
              ) : (
                "Nothing has graded this decision yet. Ask for a grading to use this."
              )}
            </p>
            <label className="dl-decide__choice">
              <input type="radio" name="dl-answer" value="other" checked={isOther} onChange={() => setChoice(OTHER)} />
              <span>Another answer</span>
            </label>
          </fieldset>
          {isOther && (
            <>
              <label className="dialog-label" htmlFor={otherId}>
                Your answer, in your words
              </label>
              <textarea id={otherId} className="input dl-decide__area" rows={3} value={otherText} onChange={(e) => setOtherText(e.target.value)} />
            </>
          )}
          <label className="dialog-label" htmlFor={noteId}>
            Note <span className="dim">(optional)</span>
          </label>
          <textarea
            id={noteId}
            className="input dl-decide__area"
            rows={2}
            placeholder="Why, for the team log and the waiting threads. Never posted on GitHub."
            value={note}
            onChange={(e) => setNote(e.target.value)}
          />

          <section className="dl-decide__preview" aria-labelledby="dl-preview-title" aria-live="polite">
            <h3 className="dialog-label" id="dl-preview-title">
              What will run
            </h3>
            {isOther && !hasText ? (
              <p className="dim dl-decide__text">Type your answer to see what it runs.</p>
            ) : previewError ? (
              <p className="dialog-error">{previewError}</p>
            ) : !preview ? (
              <p className="dim dl-decide__text">Working out what this answer runs…</p>
            ) : (
              <>
                <p className="dl-decide__summary">{preview.summary}</p>
                {preview.plan.actions.length > 0 && (
                  <ul className="dl-decide__plan">
                    {preview.plan.actions.map((a, i) => (
                      <li key={i} className="selectable">
                        {actionText(a.kind)}
                      </li>
                    ))}
                  </ul>
                )}
                <p className="dim dl-decide__text">Nothing runs until you confirm, after recording.</p>
              </>
            )}
          </section>

          {d.cannotBeUndone && (
            <div className="dl-decide__confirm">
              <p className="dl-decide__warn" id={typedHint}>
                This decision cannot be undone. Type <strong className="mono">{word}</strong> to record it.
              </p>
              <label className="sr-only" htmlFor={typedId}>
                Type {word} to confirm
              </label>
              <input
                id={typedId}
                className="input"
                autoComplete="off"
                spellCheck={false}
                aria-describedby={typedHint}
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
              />
            </div>
          )}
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
          <button type="submit" className="btn primary" disabled={!canRecord}>
            {busy ? "Recording…" : "Record this answer"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
