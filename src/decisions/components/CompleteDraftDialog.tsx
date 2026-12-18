// "Complete and confirm" on a meeting's draft: a dialog on a desktop, a sheet
// on a phone. The full record the draft proposes, prefilled from it, for the
// person to complete: a decision with its options written out (always), an
// expectation with whom and by when, a question with whom it is for. It is
// sent as the confirmation's filing, at the version the page showed, and filed
// as the viewer; a decision is filed for the team.
//
// Every problem the backend returns is shown next to the field it names; the
// rest are listed above the buttons.

import { useId, useMemo, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useApp } from "../../state/store";
import { toDecisionsError } from "../api";
import { MEETINGS_NEED_SERVICE, needsTheService, useDecisions } from "../state/store";
import type { DraftFiling, MeetingDraft, MeetingId, NewParty, Problem } from "../types";
import { DRAFT_KIND_LABEL, filedAsText } from "../lib/meetingText";
import { emptyOption, nextOptionId, OptionFields, optionFromDraft, type OptionDraft } from "./OptionFields";
import { WhoSelect, draftProblemField, usePeopleAndTeams } from "./DraftEditForm";
import "./OptionFields.css";
import "./NewDecisionDialog.css";
import "./CompleteDraftDialog.css";

/** A new draft, with what it holds. */
export type OpenDraft = MeetingDraft & { content: NonNullable<MeetingDraft["content"]> };

/** The options a decision starts with: each the meeting named, by its title, and at least two. */
function startingOptions(titles: string[]): OptionDraft[] {
  const options: OptionDraft[] = [];
  for (const title of titles) options.push({ ...emptyOption(nextOptionId(options.map((o) => o.id))), title });
  while (options.length < 2) options.push(emptyOption(nextOptionId(options.map((o) => o.id))));
  return options;
}

/** A day picked in a date field, as the time a decision's answer is due: noon that day, here. */
function dueAtOf(day: string): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day)) return null;
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d, 12).toISOString();
}

const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

/** Which field of the form a problem names, whatever wraps it. "who" and "due" are the proposal's names for them. */
function formField(field: string, kind: OpenDraft["kind"]): string {
  const f = draftProblemField(field);
  if (f === "who") return kind === "decision" ? "decider" : kind === "expectation" ? "expectedOf" : "askedOf";
  if (f === "due") return kind === "decision" ? "dueAt" : "due";
  return f;
}

export function CompleteDraftDialog({
  meeting,
  meetingTitle,
  version,
  draft,
  problems: firstProblems = [],
  onClose,
}: {
  meeting: MeetingId;
  meetingTitle: string;
  /** The meeting's version the page showed. */
  version: number;
  draft: OpenDraft;
  /** What the backend said was missing when the proposal was confirmed as it stood. */
  problems?: Problem[];
  onClose(): void;
}) {
  const p = draft.content.proposal;
  const kind = draft.kind;
  const me = useDecisions((s) => s.me?.login ?? null);
  const confirm = useDecisions((s) => s.confirmMeetingDraft);
  const projects = useApp((s) => s.config?.projects);
  const { people, teams, error: listsError } = usePeopleAndTeams();

  const [text, setText] = useState(p.text);
  const [detail, setDetail] = useState(p.detail);
  const [who, setWho] = useState<NewParty | null>(p.who ?? (kind === "decision" && me ? { kind: "person", login: me } : null));
  const [due, setDue] = useState(p.due ?? "");
  const [project, setProject] = useState(p.project ?? "");
  const [cannotBeUndone, setCannotBeUndone] = useState(false);
  const [options, setOptions] = useState<OptionDraft[]>(() => startingOptions(p.options));
  const [choices, setChoices] = useState(p.options.join("\n"));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>(firstProblems);
  const base = useId();

  const byField = useMemo(() => {
    const map = new Map<string, string>();
    for (const problem of problems) {
      const f = formField(problem.field, kind);
      if (!map.has(f)) map.set(f, problem.message);
    }
    return map;
  }, [problems, kind]);
  const known = (f: string) =>
    /^(question|whyItMatters|decider|project|dueAt|what|why|expectedOf|due|context|askedOf|choices|text|detail)$/.test(f) ||
    /^choices\[\d+\]$/.test(f) ||
    /^options\[\d+\]\.(title|whatItMeans|whatHappensNext|pros|cons|id)/.test(f) ||
    f === "options";
  const otherProblems = problems.filter((problem) => !known(formField(problem.field, kind)));
  const optionProblems = problems.map((problem) => ({ ...problem, field: formField(problem.field, kind) }));

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    // Only what the filing's own shape cannot carry is said here; every rule is the backend's.
    const local: Problem[] = [];
    const repo = project.trim();
    if (repo && !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) local.push({ field: "project", message: "Write the project as owner/name." });
    if (kind === "expectation" && !who) local.push({ field: "who", message: "Choose who it is expected of: a person or a team." });
    if (kind === "expectation" && !/^\d{4}-\d{2}-\d{2}$/.test(due)) local.push({ field: "due", message: "Choose a date." });
    if (kind === "question" && !who) local.push({ field: "who", message: "Choose whom to ask: a person or a team." });
    setError(null);
    setProblems(local);
    if (local.length) return;

    let filing: DraftFiling;
    if (kind === "decision") {
      filing = {
        kind: "decision",
        filing: {
          question: text.trim(),
          whyItMatters: detail.trim(),
          decider: who?.kind === "person" ? who.login : null,
          project: repo || null,
          area: null,
          cannotBeUndone,
          gradingDepth: "full",
          options: options.map(optionFromDraft),
          authorPick: null,
          links: [],
          linkedDecisions: [],
          readAt: [],
          dueAt: dueAtOf(due),
          // The meeting lives in the team's register, and so does what it becomes.
          visibility: "team",
        },
      };
    } else if (kind === "expectation") {
      filing = {
        kind: "expectation",
        filing: { what: text.trim(), why: detail.trim(), expectedOf: who!, due, parent: null, project: repo || null, about: [] },
      };
    } else {
      filing = {
        kind: "question",
        filing: { question: text.trim(), context: detail.trim(), askedOf: who!, choices: lines(choices), project: repo || null, blocks: [], threads: [] },
      };
    }
    setBusy(true);
    try {
      await confirm(meeting, draft.id, version, filing);
      onClose();
    } catch (e) {
      const failed = toDecisionsError(e);
      if (failed.code === "version_conflict") {
        // The page says so and shows the meeting as it is now; this form was made from what it showed before.
        onClose();
        return;
      }
      setProblems(failed.problems);
      setError(failed.problems.length ? null : needsTheService(failed) ? MEETINGS_NEED_SERVICE : failed.message);
      setBusy(false);
    }
  };

  const id = (name: string) => `${base}-${name}`;
  const problem = (name: string) => byField.get(name);
  const described = (name: string, hint?: boolean) =>
    [hint ? `${id(name)}-hint` : null, problem(name) ? `${id(name)}-problem` : null].filter(Boolean).join(" ") || undefined;
  const problemLine = (name: string) =>
    problem(name) ? (
      <span className="dialog-error" id={`${id(name)}-problem`}>
        {problem(name)}
      </span>
    ) : null;
  const textField = kind === "decision" ? "question" : kind === "expectation" ? "what" : "question";
  const detailField = kind === "decision" ? "whyItMatters" : kind === "expectation" ? "why" : "context";
  const whoField = kind === "decision" ? "decider" : kind === "expectation" ? "expectedOf" : "askedOf";
  const dueField = kind === "decision" ? "dueAt" : "due";

  return (
    <Dialog
      title={`Complete the ${DRAFT_KIND_LABEL[kind].toLowerCase()}`}
      description={`From the meeting “${meetingTitle}”. Confirming files it as you, and erases the draft.`}
      onClose={onClose}
      size="lg"
    >
      <form className="dl-new" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-new__body">
          {listsError && (
            <p className="mt-complete__away" role="status">
              {listsError}
            </p>
          )}
          <figure className="mt-complete__quote">
            <blockquote className="selectable">{draft.content.quote}</blockquote>
            {draft.content.saidBy && <figcaption className="dim">Said by {draft.content.saidBy}</figcaption>}
          </figure>

          <div className="dl-field">
            <label className="dialog-label" htmlFor={id(textField)}>
              {kind === "expectation" ? "What is expected" : "Question"}
            </label>
            <input
              id={id(textField)}
              className="input"
              placeholder={kind === "expectation" ? "One plain sentence" : "One plain sentence ending in a question mark"}
              value={text}
              aria-invalid={problem(textField) || problem("text") ? true : undefined}
              aria-describedby={described(textField)}
              onChange={(event) => setText(event.target.value)}
            />
            {problemLine(textField)}
          </div>

          <div className="dl-field">
            <label className="dialog-label" htmlFor={id(detailField)}>
              {kind === "decision" ? "Why it matters" : kind === "expectation" ? "Why" : "Context"}
              {kind !== "decision" && <span className="dim"> (optional)</span>}
            </label>
            <textarea
              id={id(detailField)}
              className="input"
              rows={2}
              value={detail}
              aria-invalid={problem(detailField) ? true : undefined}
              aria-describedby={described(detailField)}
              onChange={(event) => setDetail(event.target.value)}
            />
            {problemLine(detailField)}
          </div>

          <div className="dl-field-row">
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id(whoField)}>
                {kind === "decision" ? "Decider" : kind === "expectation" ? "Of whom" : "Asked of"}
              </label>
              <WhoSelect
                id={id(whoField)}
                kind={kind}
                value={who}
                onChange={setWho}
                people={people}
                teams={teams}
                me={me}
                invalid={problem(whoField) != null}
                describedBy={described(whoField, p.whoNamed.trim() !== "")}
              />
              {p.whoNamed.trim() && (
                <span className="dl-field__hint dim" id={`${id(whoField)}-hint`}>
                  The meeting named “{p.whoNamed.trim()}”
                </span>
              )}
              {problemLine(whoField)}
            </div>
            {/* A question is filed with no date: none is asked for. */}
            {kind !== "question" && (
              <div className="dl-field">
                <label className="dialog-label" htmlFor={id(dueField)}>
                  {kind === "expectation" ? "By" : (
                    <>
                      Answer needed by <span className="dim">(optional)</span>
                    </>
                  )}
                </label>
                <input
                  id={id(dueField)}
                  className="input"
                  type="date"
                  value={due}
                  aria-invalid={problem(dueField) ? true : undefined}
                  aria-describedby={described(dueField)}
                  onChange={(event) => setDue(event.target.value)}
                />
                {problemLine(dueField)}
              </div>
            )}
          </div>

          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("project")}>
              Project <span className="dim">(optional)</span>
            </label>
            <input
              id={id("project")}
              className="input"
              list={projects?.length ? id("projects") : undefined}
              placeholder="owner/name"
              autoComplete="off"
              spellCheck={false}
              value={project}
              aria-invalid={problem("project") ? true : undefined}
              aria-describedby={described("project")}
              onChange={(event) => setProject(event.target.value)}
            />
            {projects && projects.length > 0 && (
              <datalist id={id("projects")}>
                {projects.map((repo) => (
                  <option key={repo} value={repo} />
                ))}
              </datalist>
            )}
            {problemLine("project")}
          </div>

          {kind === "question" && (
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("choices")}>
                Answers to pick <span className="dim">(optional, one a line)</span>
              </label>
              <textarea
                id={id("choices")}
                className="input"
                rows={3}
                value={choices}
                aria-invalid={problem("choices") ? true : undefined}
                aria-describedby={described("choices")}
                onChange={(event) => setChoices(event.target.value)}
              />
              {problemLine("choices")}
            </div>
          )}

          {kind === "decision" && (
            <>
              <label className="dl-check">
                <input type="checkbox" checked={cannotBeUndone} onChange={(event) => setCannotBeUndone(event.target.checked)} />
                <span>Cannot be undone: consensus rules, a shipped protocol version, public interfaces, cryptography or fees</span>
              </label>
              <fieldset className="dl-new__options">
                <legend className="dl-new__legend">Options</legend>
                <p className="dl-field__hint dim">At least two, each written out. "Do nothing" and "decide later" count.</p>
                {problem("options") && <span className="dialog-error">{problem("options")}</span>}
                {options.map((option, i) => (
                  <section key={i} className="dl-new__option" aria-label={`Option ${option.id}`}>
                    <div className="dl-new__option-head">
                      <span className="dl-new__option-id mono">{option.id}</span>
                      {options.length > 2 && (
                        <button type="button" className="btn ghost" onClick={() => setOptions(options.filter((_, j) => j !== i))}>
                          Remove option {option.id}
                        </button>
                      )}
                    </div>
                    <OptionFields
                      value={option}
                      onChange={(next) => setOptions(options.map((x, j) => (j === i ? next : x)))}
                      problems={optionProblems}
                      index={i}
                    />
                  </section>
                ))}
                <button type="button" className="btn dl-new__add" onClick={() => setOptions([...options, emptyOption(nextOptionId(options.map((o) => o.id)))])}>
                  Add an option
                </button>
              </fieldset>
            </>
          )}

          <p className="mt-complete__as">{filedAsText(kind, who, me)}</p>

          {(error || otherProblems.length > 0) && (
            <div className="dl-new__problems" role="alert">
              {error && <p className="dialog-error">{error}</p>}
              {otherProblems.map((problem, i) => (
                <p key={i} className="dialog-error">
                  {problem.message}
                </p>
              ))}
            </div>
          )}
          {problems.length > 0 && !error && otherProblems.length === 0 && (
            <p className="dialog-error" role="alert">
              {problems.length === 1 ? "One thing needs completing; it is marked above." : `${problems.length} things need completing; each is marked above.`}
            </p>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Confirming…" : "Confirm"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
