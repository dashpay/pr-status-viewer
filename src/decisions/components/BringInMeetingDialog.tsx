// "Bring in a meeting" (desktop app only): the meeting's title, when it was
// held, and its transcript or notes pasted into a large box with a live count
// against the limit. The text stays on this computer until an agent thread on
// it drafts the decisions, expectations and questions it hears, and is
// deleted once drafted, or after 24 hours at the latest. Only the drafts reach
// the team's service.
//
// While "This computer carries out decisions" or "Draft from meetings on this
// computer" is off, the form is disabled and says which to turn on.

import { useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { Problem } from "../types";
import { MAX_MEETING_TEXT_CHARS, charCount, charCountText } from "../lib/meetingText";
import "./OptionFields.css";
import "./NewDecisionDialog.css";
import "./BringInMeetingDialog.css";

/** Why the form cannot be used while a switch is off. */
export const BRING_IN_NEEDS_RUNNER =
  "Turn on “This computer carries out decisions” and “Draft from meetings on this computer” in the Decisions settings to bring in a meeting.";

/** The sentence that says where the text goes. */
export const BRING_IN_EXPLAINED =
  "The text stays on this computer. An agent thread on this computer drafts the decisions, expectations and questions it hears, each with the words it came from, and you confirm each one. The text is deleted once it is drafted, or after 24 hours at the latest. Only the drafts go to the team's service, where only you see them.";

/** Now, as a `datetime-local` field writes it, in local time. */
function localNow(from: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${from.getFullYear()}-${pad(from.getMonth() + 1)}-${pad(from.getDate())}T${pad(from.getHours())}:${pad(from.getMinutes())}`;
}

export function BringInMeetingDialog({ onClose }: { onClose(): void }) {
  const runner = useDecisions((s) => s.runner);
  const loadRunner = useDecisions((s) => s.loadRunner);
  const bringIn = useDecisions((s) => s.bringInMeeting);
  const [title, setTitle] = useState("");
  const [heldAt, setHeldAt] = useState(() => localNow());
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const base = useId();

  useEffect(() => {
    if (!runner) void loadRunner();
  }, [runner, loadRunner]);

  const off = !runner?.enabled || !runner.draftMeetings;
  const length = useMemo(() => charCount(text), [text]);
  const over = length - MAX_MEETING_TEXT_CHARS;

  const byField = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of problems) if (!map.has(p.field)) map.set(p.field, p.message);
    return map;
  }, [problems]);
  const otherProblems = problems.filter((p) => !/^(title|heldAt|text)$/.test(p.field));

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || off) return;
    const held = new Date(heldAt);
    const local: Problem[] = [];
    if (!title.trim()) local.push({ field: "title", message: "Give the meeting a title." });
    if (Number.isNaN(held.getTime())) local.push({ field: "heldAt", message: "Give the date and time the meeting was held." });
    if (!text.trim()) local.push({ field: "text", message: "Paste the meeting's transcript or notes." });
    else if (over > 0) local.push({ field: "text", message: `The text is ${over.toLocaleString("en-US")} characters over the most this takes.` });
    setError(null);
    setProblems(local);
    if (local.length) return;
    setBusy(true);
    try {
      await bringIn({ title: title.trim(), heldAt: held.toISOString(), text });
      onClose();
    } catch (e) {
      const failed = toDecisionsError(e);
      setProblems(failed.problems);
      setError(failed.problems.length ? null : failed.message);
      setBusy(false);
    }
  };

  const id = (name: string) => `${base}-${name}`;
  const problem = (name: string) => byField.get(name);
  const problemLine = (name: string) =>
    problem(name) ? (
      <span className="dialog-error" id={`${id(name)}-problem`}>
        {problem(name)}
      </span>
    ) : null;
  const described = (name: string, ...more: string[]) =>
    [...more, problem(name) ? `${id(name)}-problem` : null].filter(Boolean).join(" ") || undefined;

  return (
    <Dialog title="Bring in a meeting" description="Paste a meeting's transcript or notes to have its decisions, expectations and questions drafted." onClose={onClose} size="lg">
      <form className="dl-new" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-new__body">
          {off && (
            <p className="mt-bring__off" role="status">
              {runner ? BRING_IN_NEEDS_RUNNER : "Reading this computer's settings…"}
            </p>
          )}
          <fieldset className="mt-bring__fields" disabled={off}>
            <div className="dl-field-row">
              <div className="dl-field">
                <label className="dialog-label" htmlFor={id("title")}>
                  Title
                </label>
                <input
                  id={id("title")}
                  className="input"
                  placeholder="Platform standup"
                  value={title}
                  aria-invalid={problem("title") ? true : undefined}
                  aria-describedby={described("title")}
                  onChange={(event) => setTitle(event.target.value)}
                />
                {problemLine("title")}
              </div>
              <div className="dl-field">
                <label className="dialog-label" htmlFor={id("heldAt")}>
                  Held
                </label>
                <input
                  id={id("heldAt")}
                  className="input"
                  type="datetime-local"
                  value={heldAt}
                  aria-invalid={problem("heldAt") ? true : undefined}
                  aria-describedby={described("heldAt")}
                  onChange={(event) => setHeldAt(event.target.value)}
                />
                {problemLine("heldAt")}
              </div>
            </div>
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("text")}>
                Transcript or notes
              </label>
              <textarea
                id={id("text")}
                className="input mt-bring__text"
                rows={14}
                spellCheck={false}
                value={text}
                aria-invalid={problem("text") || over > 0 ? true : undefined}
                aria-describedby={described("text", `${id("text")}-count`, `${id("text")}-about`)}
                onChange={(event) => setText(event.target.value)}
              />
              <span className={`mt-bring__count${over > 0 ? " over" : ""}`} id={`${id("text")}-count`}>
                {charCountText(length)}
                {over > 0 && `: ${over.toLocaleString("en-US")} too many`}
              </span>
              {problemLine("text")}
            </div>
          </fieldset>
          <p className="dl-field__hint dim mt-bring__about" id={`${id("text")}-about`}>
            {BRING_IN_EXPLAINED}
          </p>
          {(error || otherProblems.length > 0) && (
            <div className="dl-new__problems" role="alert">
              {error && <p className="dialog-error">{error}</p>}
              {otherProblems.map((p, i) => (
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
          <button type="submit" className="btn primary" disabled={busy || off}>
            {busy ? "Bringing it in…" : "Bring it in"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
