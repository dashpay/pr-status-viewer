// New expectation: a dialog on a desktop, a sheet on a phone. What is
// expected, in one line; of whom, a person from the people who may sign in
// or a team from the teams list; the date; why; the project; and what it is
// about: epics, issues, pull requests and decisions. Opened from "Add a
// sub-expectation", the expectation it serves is set and shown.
//
// The viewer is who expects it. Every problem the backend returns is shown
// next to the field it names (`problems[].field`); the rest are listed above
// the buttons. A key made once per form is sent with every try, so a retry
// never files twice.

import { useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useApp } from "../../state/store";
import { toDecisionsError } from "../api";
import { EXPECTATIONS_NEED_SERVICE, needsTheService, useDecisions } from "../state/store";
import type { About, ExpectationView, NewExpectation, NewParty, Person, Problem, Team } from "../types";
import { ABOUT_KIND_LABEL, aboutText, dayText, localDay, partyText } from "../lib/expectationText";
import { LINK_KIND_HINT, parseLinkInput } from "../lib/linkInput";
import { sameLogin } from "../lib/text";
import { useOpenExpectation } from "../useNav";
import { EXPECTATIONS } from "../nav";
import { newIdempotencyKey } from "./NewDecisionDialog";
import "./OptionFields.css";
import "./NewDecisionDialog.css";
import "./NewExpectationDialog.css";

const ABOUT_KINDS: About["kind"][] = ["epic", "issue", "pullRequest", "decision"];

/** What the person typed as the thing it is about, or a sentence saying what is wrong with its shape. */
export function parseAbout(kind: About["kind"], text: string): About | string {
  const target = parseLinkInput(kind, text);
  if (typeof target === "string") return target;
  switch (target.kind) {
    case "decision":
      return { kind: "decision", decision: target.decision };
    case "epic":
    case "issue":
    case "pullRequest":
      // A github.com link says by itself whether it is a pull request or an issue.
      return { kind: target.kind, repo: target.repo, number: target.number };
    default:
      return "Use owner/name#123, a github.com link or a decision's id.";
  }
}

/** The party an option of "Of whom" names: `person:<login>` or `team:<name>`. */
function partyOf(value: string): NewParty | null {
  const [kind, name] = [value.slice(0, value.indexOf(":")), value.slice(value.indexOf(":") + 1)];
  if (!name) return null;
  if (kind === "person") return { kind: "person", login: name };
  if (kind === "team") return { kind: "team", team: name };
  return null;
}

export function NewExpectationDialog({ parent, onClose }: { parent?: ExpectationView; onClose(): void }) {
  const me = useDecisions((s) => s.me?.login ?? null);
  const fileExpectation = useDecisions((s) => s.fileExpectation);
  const listPeople = useDecisions((s) => s.people);
  const listTeams = useDecisions((s) => s.teams);
  const projects = useApp((s) => s.config?.projects);
  const openExpectation = useOpenExpectation();

  const [key] = useState(newIdempotencyKey);
  const [what, setWhat] = useState("");
  // "", `person:<login>` or `team:<name>`.
  const [of, setOf] = useState("");
  const [due, setDue] = useState(() => parent?.expectation.due ?? localDay(7));
  const [why, setWhy] = useState("");
  const [project, setProject] = useState(parent?.expectation.project ?? "");
  const [about, setAbout] = useState<About[]>([]);
  const [people, setPeople] = useState<Person[] | null>(null);
  const [teams, setTeams] = useState<Team[] | null>(null);
  // Why the lists to choose from are not there: the service is away, or it refused.
  const [listsError, setListsError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const base = useId();

  // The two lists to choose from: the people who may sign in, and the teams.
  useEffect(() => {
    let live = true;
    const failed = (e: unknown) => {
      if (live) setListsError(needsTheService(e) ? EXPECTATIONS_NEED_SERVICE : toDecisionsError(e).message);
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

  const byField = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of problems) if (!map.has(p.field)) map.set(p.field, p.message);
    return map;
  }, [problems]);
  const known = (field: string) => /^(what|why|expectedOf|due|project|parent)$/.test(field) || /^about(\[\d+\])?(\.number)?$/.test(field);
  const otherProblems = problems.filter((p) => !known(p.field));

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    // Only what the filing's own shape cannot carry is said here; every rule is the backend's.
    const local: Problem[] = [];
    const expectedOf = partyOf(of);
    if (!expectedOf) local.push({ field: "expectedOf", message: "Choose who it is expected of: a person or a team." });
    if (!/^\d{4}-\d{2}-\d{2}$/.test(due)) local.push({ field: "due", message: "Choose a date." });
    const repo = project.trim();
    if (repo && !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) local.push({ field: "project", message: "Write the project as owner/name." });
    setError(null);
    setProblems(local);
    if (local.length || !expectedOf) return;

    const filing: NewExpectation = {
      what: what.trim(),
      why: why.trim(),
      expectedOf,
      due,
      parent: parent?.expectation.id ?? null,
      project: repo || null,
      about,
    };
    setBusy(true);
    try {
      const view = await fileExpectation(key, filing);
      onClose();
      // A sub-expectation shows on the page it was added from; a new one opens.
      if (!parent) openExpectation(view.expectation.id, EXPECTATIONS);
    } catch (err) {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.problems.length ? null : needsTheService(failed) ? EXPECTATIONS_NEED_SERVICE : failed.message);
      setBusy(false);
    }
  };

  const id = (name: string) => `${base}-${name}`;
  const fieldProblem = (name: string) => byField.get(name);
  const described = (name: string, hint?: boolean) =>
    [hint ? `${id(name)}-hint` : null, fieldProblem(name) ? `${id(name)}-problem` : null].filter(Boolean).join(" ") || undefined;
  const problemLine = (name: string) =>
    fieldProblem(name) ? (
      <span className="dialog-error" id={`${id(name)}-problem`}>
        {fieldProblem(name)}
      </span>
    ) : null;
  // An expectation is of someone else, so the viewer is not offered.
  const others = (people ?? []).filter((p) => !sameLogin(p.login, me));
  const loading = people == null || teams == null;

  return (
    <Dialog
      title={parent ? "Add a sub-expectation" : "New expectation"}
      description={
        parent
          ? "A part of it that you need from someone else, sooner."
          : "Something you expect of another person, or of a team, by a date. They agree, offer another date, ask a follow-up or decline."
      }
      onClose={onClose}
      size="lg"
    >
      <form className="dl-new" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-new__body">
          {listsError && (
            <p className="ex-new__away" role="status">
              {listsError}
            </p>
          )}
          {parent && (
            <div className="dl-field">
              <span className="dialog-label">Serves</span>
              <p className="ex-new__parent">
                <span className="mono">{parent.expectation.id}</span> {parent.expectation.what}{" "}
                <span className="dim">By {dayText(parent.expectation.due)}</span>
              </p>
              {problemLine("parent")}
            </div>
          )}
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("what")}>
              What is expected
            </label>
            <input
              id={id("what")}
              className="input"
              placeholder="One plain sentence"
              value={what}
              aria-invalid={fieldProblem("what") ? true : undefined}
              aria-describedby={described("what")}
              onChange={(event) => setWhat(event.target.value)}
            />
            {problemLine("what")}
          </div>
          <div className="dl-field-row">
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("expectedOf")}>
                Of whom
              </label>
              <select
                id={id("expectedOf")}
                className="input"
                value={of}
                aria-invalid={fieldProblem("expectedOf") ? true : undefined}
                aria-describedby={described("expectedOf", true)}
                onChange={(event) => setOf(event.target.value)}
              >
                <option value="">{loading ? "Loading people and teams…" : "Choose a person or a team"}</option>
                {others.length > 0 && (
                  <optgroup label="People">
                    {others.map((p) => (
                      <option key={p.login} value={`person:${p.login}`}>
                        {p.login}
                      </option>
                    ))}
                  </optgroup>
                )}
                {teams && teams.length > 0 && (
                  <optgroup label="Teams">
                    {teams.map((t) => (
                      <option key={t.name} value={`team:${t.name}`}>
                        {partyText({ kind: "team", team: t.name, answers: t.lead })}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>
              <span className="dl-field__hint dim" id={`${id("expectedOf")}-hint`}>
                Something expected of a team goes to its lead, so it always waits on someone with a name.
              </span>
              {problemLine("expectedOf")}
            </div>
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("due")}>
                By
              </label>
              <input
                id={id("due")}
                className="input"
                type="date"
                value={due}
                aria-invalid={fieldProblem("due") ? true : undefined}
                aria-describedby={described("due")}
                onChange={(event) => setDue(event.target.value)}
              />
              {problemLine("due")}
            </div>
          </div>
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("why")}>
              Why <span className="dim">(optional)</span>
            </label>
            <textarea
              id={id("why")}
              className="input"
              rows={2}
              placeholder="Why it matters, or what “complete” means here"
              value={why}
              aria-invalid={fieldProblem("why") ? true : undefined}
              aria-describedby={described("why")}
              onChange={(event) => setWhy(event.target.value)}
            />
            {problemLine("why")}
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
              aria-invalid={fieldProblem("project") ? true : undefined}
              aria-describedby={described("project")}
              onChange={(event) => setProject(event.target.value)}
            />
            {projects && projects.length > 0 && (
              <datalist id={id("projects")}>
                {projects.map((p) => (
                  <option key={p} value={p} />
                ))}
              </datalist>
            )}
            {problemLine("project")}
          </div>

          <AboutEditor about={about} onChange={setAbout} problems={problems} />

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
          {problems.length > 0 && !error && otherProblems.length === 0 && (
            <p className="dialog-error" role="alert">
              {problems.length === 1 ? "One thing needs fixing; it is marked above." : `${problems.length} things need fixing; each is marked above.`}
            </p>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Filing…" : parent ? "Add the sub-expectation" : "File the expectation"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/**
 * The list of epics, issues, pull requests and decisions a record names, with
 * a line to add one. An expectation's "what it is about" and a question's
 * "what waits on it" are the same list under another name: `field` is the
 * name the backend's problems use for it.
 */
export function AboutEditor({
  about,
  onChange,
  problems,
  field = "about",
  legend = "What it is about",
  hint = "Roadmap epics, issues, pull requests and decisions. The tasks themselves stay on GitHub.",
}: {
  about: About[];
  onChange(about: About[]): void;
  problems: Problem[];
  field?: string;
  legend?: string;
  hint?: string;
}) {
  const [kind, setKind] = useState<About["kind"]>("epic");
  const [text, setText] = useState("");
  const [invalid, setInvalid] = useState<string | null>(null);
  const base = useId();
  const add = () => {
    const parsed = parseAbout(kind, text);
    if (typeof parsed === "string") {
      setInvalid(parsed);
      return;
    }
    setInvalid(null);
    onChange([...about, parsed]);
    setText("");
  };
  const itemProblem = (i: number) => problems.find((p) => p.field === `${field}[${i}]` || p.field.startsWith(`${field}[${i}].`))?.message;
  const listProblem = problems.find((p) => p.field === field)?.message;
  return (
    <fieldset className="dl-new__links">
      <legend className="dl-new__legend">{legend}</legend>
      <p className="dl-field__hint dim">{hint}</p>
      {about.length > 0 && (
        <ul className="dl-new__link-list">
          {about.map((a, i) => (
            <li key={i}>
              <span>{aboutText(a)}</span>
              <button type="button" className="btn ghost" aria-label={`Remove ${aboutText(a)}`} onClick={() => onChange(about.filter((_, j) => j !== i))}>
                Remove
              </button>
              {itemProblem(i) && <span className="dialog-error">{itemProblem(i)}</span>}
            </li>
          ))}
        </ul>
      )}
      <div className="ex-new__about-add">
        <label className="sr-only" htmlFor={`${base}-kind`}>
          What kind
        </label>
        <select id={`${base}-kind`} className="input" value={kind} onChange={(event) => setKind(event.target.value as About["kind"])}>
          {ABOUT_KINDS.map((k) => (
            <option key={k} value={k}>
              {ABOUT_KIND_LABEL[k]}
            </option>
          ))}
        </select>
        <label className="sr-only" htmlFor={`${base}-text`}>
          {ABOUT_KIND_LABEL[kind]}
        </label>
        <input
          id={`${base}-text`}
          className="input"
          placeholder={LINK_KIND_HINT[kind]}
          autoComplete="off"
          spellCheck={false}
          value={text}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
        />
        <button type="button" className="btn" disabled={!text.trim()} onClick={add}>
          Add
        </button>
      </div>
      {invalid && <span className="dialog-error">{invalid}</span>}
      {listProblem && <span className="dialog-error">{listProblem}</span>}
    </fieldset>
  );
}
