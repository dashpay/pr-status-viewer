// Edit on a meeting's draft: the proposal's fields in place of the card, saved
// at the version the page showed. Its kind stays. Also what the completion
// form shares with it: the people and teams to choose from, and the field
// that names who.
//
// Every problem the backend returns is shown next to the field it names; the
// rest are listed above the buttons.

import { useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { toDecisionsError } from "../api";
import { MEETINGS_NEED_SERVICE, needsTheService, useDecisions } from "../state/store";
import type { DraftKind, DraftProposal, MeetingDraft, MeetingId, NewParty, Person, Problem, Team } from "../types";
import { DUE_LABEL, OPTIONS_LABEL, WHO_LABEL } from "../lib/meetingText";
import { sameLogin } from "../lib/text";
import "./OptionFields.css";
import "./DraftEditForm.css";

/** The people who may sign in and the teams, to choose who from. null while they are read. */
export function usePeopleAndTeams(): { people: Person[] | null; teams: Team[] | null; error: string | null } {
  const listPeople = useDecisions((s) => s.people);
  const listTeams = useDecisions((s) => s.teams);
  const [people, setPeople] = useState<Person[] | null>(null);
  const [teams, setTeams] = useState<Team[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    const failed = (e: unknown) => {
      if (live) setError(needsTheService(e) ? MEETINGS_NEED_SERVICE : toDecisionsError(e).message);
    };
    listPeople()
      .then((found) => live && setPeople(found))
      .catch((e: unknown) => {
        if (live) setPeople([]);
        failed(e);
      });
    listTeams()
      .then((found) => live && setTeams(found))
      .catch((e: unknown) => {
        if (live) setTeams([]);
        failed(e);
      });
    return () => {
      live = false;
    };
  }, [listPeople, listTeams]);
  return { people, teams, error };
}

/** A party as an option's value: `person:<login>` or `team:<name>`, or "" for nobody. */
export function partyValue(party: NewParty | null): string {
  if (!party) return "";
  return party.kind === "person" ? `person:${party.login}` : `team:${party.team}`;
}

/** The party an option's value names. */
export function partyFrom(value: string): NewParty | null {
  const at = value.indexOf(":");
  if (at < 0) return null;
  const [kind, name] = [value.slice(0, at), value.slice(at + 1)];
  if (!name) return null;
  if (kind === "person") return { kind: "person", login: name };
  if (kind === "team") return { kind: "team", team: name };
  return null;
}

/**
 * Who a draft names, chosen from the people who may sign in and, except for a
 * decision, the teams. A decision may be the viewer's own; an expectation or a
 * question is of someone else.
 */
export function WhoSelect({
  id,
  kind,
  value,
  onChange,
  people,
  teams,
  me,
  describedBy,
  invalid,
}: {
  id: string;
  kind: DraftKind;
  value: NewParty | null;
  onChange(party: NewParty | null): void;
  people: Person[] | null;
  teams: Team[] | null;
  me: string | null;
  describedBy?: string;
  invalid?: boolean;
}) {
  const loading = people == null || teams == null;
  const shownPeople = (people ?? []).filter((p) => kind === "decision" || !sameLogin(p.login, me));
  const shownTeams = kind === "decision" ? [] : (teams ?? []);
  const current = partyValue(value);
  // What the draft names stays choosable while the lists are read, or when they do not hold it.
  const listed =
    current === "" ||
    shownPeople.some((p) => partyValue({ kind: "person", login: p.login }) === current) ||
    shownTeams.some((t) => partyValue({ kind: "team", team: t.name }) === current);
  return (
    <select
      id={id}
      className="input"
      value={current}
      aria-invalid={invalid ? true : undefined}
      aria-describedby={describedBy}
      onChange={(event) => onChange(partyFrom(event.target.value))}
    >
      <option value="">{loading ? "Loading people and teams…" : kind === "decision" ? "Choose a person" : "Choose a person or a team"}</option>
      {!listed && value && <option value={current}>{value.kind === "person" ? value.login : `the ${value.team} team`}</option>}
      {shownPeople.length > 0 && (
        <optgroup label="People">
          {shownPeople.map((p) => (
            <option key={p.login} value={`person:${p.login}`}>
              {sameLogin(p.login, me) ? `you (${p.login})` : p.login}
            </option>
          ))}
        </optgroup>
      )}
      {shownTeams.length > 0 && (
        <optgroup label="Teams">
          {shownTeams.map((t) => (
            <option key={t.name} value={`team:${t.name}`}>
              the {t.name} team ({t.lead})
            </option>
          ))}
        </optgroup>
      )}
    </select>
  );
}

/** A problem's field with the paths the request wraps it in taken off: `filing.filing.question` -> `question`, `proposal.text` -> `text`. */
export function draftProblemField(field: string): string {
  return field.replace(/^(?:filing\.)+/, "").replace(/^proposal\./, "");
}

const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

export function DraftEditForm({
  meeting,
  version,
  draft,
  onDone,
}: {
  meeting: MeetingId;
  /** The meeting's version the page showed. */
  version: number;
  draft: MeetingDraft & { content: NonNullable<MeetingDraft["content"]> };
  onDone(): void;
}) {
  const proposal = draft.content.proposal;
  const kind = draft.kind;
  const me = useDecisions((s) => s.me?.login ?? null);
  const edit = useDecisions((s) => s.editMeetingDraft);
  const { people, teams, error: listsError } = usePeopleAndTeams();
  const [text, setText] = useState(proposal.text);
  const [detail, setDetail] = useState(proposal.detail);
  const [who, setWho] = useState<NewParty | null>(proposal.who);
  const [due, setDue] = useState(proposal.due ?? "");
  const [options, setOptions] = useState(proposal.options.join("\n"));
  const [project, setProject] = useState(proposal.project ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const base = useId();

  const byField = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of problems) {
      const field = draftProblemField(p.field).replace(/^options\[\d+\]$/, "options");
      if (!map.has(field)) map.set(field, p.message);
    }
    return map;
  }, [problems]);
  const known = (field: string) => /^(text|detail|who|whoNamed|due|options|project)$/.test(field);
  const otherProblems = problems.filter((p) => !known(draftProblemField(p.field).replace(/^options\[\d+\]$/, "options")));

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const repo = project.trim();
    if (repo && !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) {
      setProblems([{ field: "project", message: "Write the project as owner/name." }]);
      return;
    }
    const next: DraftProposal = {
      kind,
      text: text.trim(),
      detail: detail.trim(),
      who,
      whoNamed: proposal.whoNamed,
      due: /^\d{4}-\d{2}-\d{2}$/.test(due) ? due : null,
      options: kind === "expectation" ? proposal.options : lines(options),
      project: repo || null,
    };
    setBusy(true);
    setError(null);
    setProblems([]);
    try {
      await edit(meeting, draft.id, version, next);
      onDone();
    } catch (e) {
      const failed = toDecisionsError(e);
      if (failed.code === "version_conflict") {
        // The page says so, and shows the meeting as it is now.
        onDone();
        return;
      }
      setProblems(failed.problems);
      setError(failed.problems.length ? null : needsTheService(failed) ? MEETINGS_NEED_SERVICE : failed.message);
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
  const described = (name: string, hint?: boolean) =>
    [hint ? `${id(name)}-hint` : null, problem(name) ? `${id(name)}-problem` : null].filter(Boolean).join(" ") || undefined;

  return (
    <form className="mt-edit" onSubmit={(event) => void save(event)} noValidate aria-label={`Edit draft ${draft.id}`}>
      {listsError && (
        <p className="mt-edit__away" role="status">
          {listsError}
        </p>
      )}
      <div className="dl-field">
        <label className="dialog-label" htmlFor={id("text")}>
          {kind === "expectation" ? "What is expected" : "Question"}
        </label>
        <input
          id={id("text")}
          className="input"
          value={text}
          aria-invalid={problem("text") ? true : undefined}
          aria-describedby={described("text")}
          onChange={(event) => setText(event.target.value)}
        />
        {problemLine("text")}
      </div>
      <div className="dl-field">
        <label className="dialog-label" htmlFor={id("detail")}>
          {kind === "decision" ? "Why it matters" : kind === "expectation" ? "Why" : "Context"} <span className="dim">(optional)</span>
        </label>
        <textarea
          id={id("detail")}
          className="input"
          rows={2}
          value={detail}
          aria-invalid={problem("detail") ? true : undefined}
          aria-describedby={described("detail")}
          onChange={(event) => setDetail(event.target.value)}
        />
        {problemLine("detail")}
      </div>
      <div className="dl-field-row">
        <div className="dl-field">
          <label className="dialog-label" htmlFor={id("who")}>
            {WHO_LABEL[kind]}
          </label>
          <WhoSelect
            id={id("who")}
            kind={kind}
            value={who}
            onChange={setWho}
            people={people}
            teams={teams}
            me={me}
            invalid={problem("who") != null}
            describedBy={described("who", proposal.whoNamed.trim() !== "")}
          />
          {proposal.whoNamed.trim() && (
            <span className="dl-field__hint dim" id={`${id("who")}-hint`}>
              The meeting named “{proposal.whoNamed.trim()}”
            </span>
          )}
          {problemLine("who")}
        </div>
        {/* A question is filed with no date: none is asked for. */}
        {kind !== "question" && (
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("due")}>
              {DUE_LABEL[kind]} <span className="dim">(optional)</span>
            </label>
            <input
              id={id("due")}
              className="input"
              type="date"
              value={due}
              aria-invalid={problem("due") ? true : undefined}
              aria-describedby={described("due")}
              onChange={(event) => setDue(event.target.value)}
            />
            {problemLine("due")}
          </div>
        )}
      </div>
      {kind !== "expectation" && (
        <div className="dl-field">
          <label className="dialog-label" htmlFor={id("options")}>
            {OPTIONS_LABEL[kind]} <span className="dim">(one a line)</span>
          </label>
          <textarea
            id={id("options")}
            className="input"
            rows={3}
            value={options}
            aria-invalid={problem("options") ? true : undefined}
            aria-describedby={described("options")}
            onChange={(event) => setOptions(event.target.value)}
          />
          {problemLine("options")}
        </div>
      )}
      <div className="dl-field">
        <label className="dialog-label" htmlFor={id("project")}>
          Project <span className="dim">(optional)</span>
        </label>
        <input
          id={id("project")}
          className="input"
          placeholder="owner/name"
          autoComplete="off"
          spellCheck={false}
          value={project}
          aria-invalid={problem("project") ? true : undefined}
          aria-describedby={described("project")}
          onChange={(event) => setProject(event.target.value)}
        />
        {problemLine("project")}
      </div>
      {(error || otherProblems.length > 0) && (
        <div className="mt-edit__problems" role="alert">
          {error && <p className="dialog-error">{error}</p>}
          {otherProblems.map((p, i) => (
            <p key={i} className="dialog-error">
              {p.message}
            </p>
          ))}
        </div>
      )}
      <div className="mt-edit__actions">
        <button type="button" className="btn" onClick={onDone}>
          Cancel
        </button>
        <button type="submit" className="btn primary" disabled={busy}>
          {busy ? "Saving…" : "Save"}
        </button>
      </div>
    </form>
  );
}
