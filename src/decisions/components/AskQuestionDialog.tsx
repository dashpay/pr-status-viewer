// Ask a question: a dialog on a desktop, a sheet on a phone. The question,
// in one line; whom, a person from the people who may sign in or a team from
// the teams list; context; short answers to pick from, with a "Yes / No"
// shortcut; the project; what waits on the answer; and, in the desktop app,
// the T3 Code threads to tell once it is answered.
//
// In the desktop app there is also a switch, "Have an agent prepare it as a
// decision". With it on no question is asked: this computer starts one T3
// Code thread that reads the code and files a decision for the person asked.
// It can be used only while "This computer carries out decisions" is on.
//
// The viewer is who asks. Every problem the backend returns is shown next to
// the field it names (`problems[].field`); the rest are listed above the
// buttons. A key made once per form is sent with every try, so a retry never
// asks twice.

import { useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useApp } from "../../state/store";
import { useIsPhone } from "../../lib/layout";
import { toDecisionsError } from "../api";
import { QUESTIONS_NEED_SERVICE, needsTheService, useDecisions } from "../state/store";
import type { About, NewParty, NewQuestion, Person, Problem, Team } from "../types";
import { partyText } from "../lib/expectationText";
import { sameLogin } from "../lib/text";
import { useOpenQuestion } from "../useNav";
import { QUESTIONS } from "../nav";
import { newIdempotencyKey } from "./NewDecisionDialog";
import { AboutEditor } from "./NewExpectationDialog";
import "./OptionFields.css";
import "./NewDecisionDialog.css";
import "./NewExpectationDialog.css";
import "./SettingsDialog.css";
import "./AskQuestionDialog.css";

/** Why the switch cannot be used while the runner is off. */
export const PREPARE_NEEDS_RUNNER = "Turn on “This computer carries out decisions” in the Decisions settings to use this.";

/** The party an option of "Whom" names: `person:<login>` or `team:<name>`. */
function partyOf(value: string): NewParty | null {
  const [kind, name] = [value.slice(0, value.indexOf(":")), value.slice(value.indexOf(":") + 1)];
  if (!name) return null;
  if (kind === "person") return { kind: "person", login: name };
  if (kind === "team") return { kind: "team", team: name };
  return null;
}

/** The field of the form a problem belongs beside. */
function fieldOf(field: string): string | null {
  if (/^(question|context|askedOf|project)$/.test(field)) return field;
  if (/^choices(\[\d+\])?$/.test(field)) return "choices";
  if (/^threads(\[\d+\])?$/.test(field)) return "threads";
  if (/^blocks(\[\d+\])?(\.number)?$/.test(field)) return "blocks";
  return null;
}

export function AskQuestionDialog({ onClose }: { onClose(): void }) {
  const me = useDecisions((s) => s.me?.login ?? null);
  const fileQuestion = useDecisions((s) => s.fileQuestion);
  const prepareQuestion = useDecisions((s) => s.prepareQuestion);
  const listPeople = useDecisions((s) => s.people);
  const listTeams = useDecisions((s) => s.teams);
  const runner = useDecisions((s) => s.runner);
  const loadRunner = useDecisions((s) => s.loadRunner);
  const canPrepare = useDecisions((s) => s.features.prepareQuestion);
  const inApp = useDecisions((s) => s.mode === "app");
  const isPhone = useIsPhone();
  const projects = useApp((s) => s.config?.projects);
  const openQuestion = useOpenQuestion();
  // What acts in T3 Code, or names its threads, is the desktop app's.
  const desktopApp = inApp && !isPhone;
  const offerPrepare = desktopApp && canPrepare;

  const [key] = useState(newIdempotencyKey);
  const [question, setQuestion] = useState("");
  // "", `person:<login>` or `team:<name>`.
  const [of, setOf] = useState("");
  const [context, setContext] = useState("");
  const [choices, setChoices] = useState<string[]>([]);
  const [project, setProject] = useState("");
  const [blocks, setBlocks] = useState<About[]>([]);
  const [threads, setThreads] = useState<string[]>([]);
  const [prepare, setPrepare] = useState(false);
  const [people, setPeople] = useState<Person[] | null>(null);
  const [teams, setTeams] = useState<Team[] | null>(null);
  // Why the lists to choose from are not there: the service is away, or it refused.
  const [listsError, setListsError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  // The person a thread is preparing a decision for, once one was started.
  const [preparedFor, setPreparedFor] = useState<string | null>(null);
  const base = useId();

  // The two lists to choose from: the people who may sign in, and the teams.
  useEffect(() => {
    let live = true;
    const failed = (e: unknown) => {
      if (live) setListsError(needsTheService(e) ? QUESTIONS_NEED_SERVICE : toDecisionsError(e).message);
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

  // Whether the switch can be used is the runner's own setting.
  useEffect(() => {
    if (offerPrepare && !runner) void loadRunner();
  }, [offerPrepare, runner, loadRunner]);
  const runnerOn = runner?.enabled === true;
  const preparing = offerPrepare && runnerOn && prepare;

  const byField = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of problems) {
      const field = fieldOf(p.field);
      if (field && !map.has(field)) map.set(field, p.message);
    }
    return map;
  }, [problems]);
  const otherProblems = problems.filter((p) => fieldOf(p.field) == null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    // Only what the request's own shape cannot carry is said here; every rule is the backend's.
    const local: Problem[] = [];
    const askedOf = partyOf(of);
    if (!askedOf || (preparing && askedOf.kind !== "person")) {
      local.push({ field: "askedOf", message: preparing ? "Choose whom to ask. A prepared decision is for one person." : "Choose whom to ask: a person or a team." });
    }
    const repo = project.trim();
    if (repo && !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) local.push({ field: "project", message: "Write the project as owner/name." });
    else if (preparing && !repo) local.push({ field: "project", message: "Name the project. The thread reads its code." });
    setError(null);
    setProblems(local);
    if (local.length || !askedOf) return;

    setBusy(true);
    try {
      if (preparing && askedOf.kind === "person") {
        await prepareQuestion({ question: question.trim(), context: context.trim(), askedOf: askedOf.login, project: repo, blocks });
        setPreparedFor(askedOf.login);
        setBusy(false);
        return;
      }
      const asked: NewQuestion = {
        question: question.trim(),
        context: context.trim(),
        askedOf,
        choices: choices.map((choice) => choice.trim()).filter(Boolean),
        project: repo || null,
        blocks,
        threads: desktopApp ? threads : [],
      };
      const view = await fileQuestion(key, asked);
      onClose();
      openQuestion(view.question.id, QUESTIONS);
    } catch (err) {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.problems.length ? null : !preparing && needsTheService(failed) ? QUESTIONS_NEED_SERVICE : failed.message);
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
  // A question is for someone else, so the viewer is not offered.
  const others = (people ?? []).filter((p) => !sameLogin(p.login, me));
  const loading = people == null || teams == null;

  if (preparedFor) {
    return (
      <Dialog title="Ask a question" onClose={onClose} size="md">
        <div className="dialog-body">
          <p className="qn-ask__prepared" role="status">
            A thread is preparing it. It will arrive as a decision for {preparedFor}.
          </p>
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn primary" onClick={onClose}>
            Close
          </button>
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog
      title="Ask a question"
      description="A plain question for another person, or for a team. It reaches them at once, and they answer yes, no, or in their own words."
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
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("question")}>
              Question
            </label>
            <input
              id={id("question")}
              className="input"
              placeholder="One line that ends in a question mark"
              value={question}
              aria-invalid={fieldProblem("question") ? true : undefined}
              aria-describedby={described("question")}
              onChange={(event) => setQuestion(event.target.value)}
            />
            {problemLine("question")}
          </div>
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("askedOf")}>
              Whom
            </label>
            <select
              id={id("askedOf")}
              className="input"
              value={of}
              aria-invalid={fieldProblem("askedOf") ? true : undefined}
              aria-describedby={described("askedOf", true)}
              onChange={(event) => setOf(event.target.value)}
            >
              <option value="">{loading ? "Loading people and teams…" : preparing ? "Choose a person" : "Choose a person or a team"}</option>
              {others.length > 0 && (
                <optgroup label="People">
                  {others.map((p) => (
                    <option key={p.login} value={`person:${p.login}`}>
                      {p.login}
                    </option>
                  ))}
                </optgroup>
              )}
              {/* A prepared decision has one decider, so a team is not offered with the switch on. */}
              {!preparing && teams && teams.length > 0 && (
                <optgroup label="Teams">
                  {teams.map((t) => (
                    <option key={t.name} value={`team:${t.name}`}>
                      {partyText({ kind: "team", team: t.name, answers: t.lead })}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
            <span className="dl-field__hint dim" id={`${id("askedOf")}-hint`}>
              A question for a team goes to its lead, so it always waits on someone with a name.
            </span>
            {problemLine("askedOf")}
          </div>
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("context")}>
              Context <span className="dim">(optional)</span>
            </label>
            <textarea
              id={id("context")}
              className="input"
              rows={2}
              placeholder="What they need to know to answer"
              value={context}
              aria-invalid={fieldProblem("context") ? true : undefined}
              aria-describedby={described("context")}
              onChange={(event) => setContext(event.target.value)}
            />
            {problemLine("context")}
          </div>

          {!preparing && <ChoicesEditor choices={choices} onChange={setChoices} problems={problems} />}

          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("project")}>
              Project {!preparing && <span className="dim">(optional)</span>}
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

          <AboutEditor
            about={blocks}
            onChange={setBlocks}
            problems={problems}
            field="blocks"
            legend="What waits on the answer"
            hint="Roadmap epics, issues, pull requests and decisions that wait on it."
          />

          {desktopApp && !preparing && <ThreadsEditor threads={threads} onChange={setThreads} problems={problems} />}

          {offerPrepare && (
            <div className="dl-field qn-ask__prepare">
              <label className="dl-settings__switch" htmlFor={id("prepare")}>
                <input
                  id={id("prepare")}
                  type="checkbox"
                  role="switch"
                  checked={preparing}
                  disabled={!runnerOn}
                  aria-describedby={`${id("prepare")}-hint`}
                  onChange={(event) => {
                    setPrepare(event.target.checked);
                    // A team is not offered with the switch on, so one chosen before is dropped.
                    if (event.target.checked && of.startsWith("team:")) setOf("");
                  }}
                />
                {/* The space keeps the switch's accessible name readable; flex layout ignores it. */}
                <span className="dl-settings__switch-label">Have an agent prepare it as a decision</span>{" "}
                <span className="dl-settings__switch-state">{preparing ? "On" : "Off"}</span>
              </label>
              <span className="dl-field__hint dim" id={`${id("prepare")}-hint`}>
                {runnerOn
                  ? "No question is asked. This computer starts one T3 Code thread that reads the code and files a decision for the person you choose, with the options written out."
                  : PREPARE_NEEDS_RUNNER}
              </span>
            </div>
          )}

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
            {busy ? (preparing ? "Starting the thread…" : "Asking…") : preparing ? "Have it prepared" : "Ask the question"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function ChoicesEditor({ choices, onChange, problems }: { choices: string[]; onChange(choices: string[]): void; problems: Problem[] }) {
  const base = useId();
  const itemProblem = (i: number) => problems.find((p) => p.field === `choices[${i}]`)?.message;
  const listProblem = problems.find((p) => p.field === "choices")?.message;
  const set = (i: number, value: string) => onChange(choices.map((choice, j) => (j === i ? value : choice)));
  return (
    <fieldset className="dl-new__links">
      <legend className="dl-new__legend">
        Answers to pick from <span className="dim">(optional)</span>
      </legend>
      <p className="dl-field__hint dim">Short answers they can pick with one press. They can always answer in their own words instead.</p>
      {choices.length > 0 && (
        <ul className="dl-new__link-list qn-ask__choices">
          {choices.map((choice, i) => (
            <li key={i}>
              <label className="sr-only" htmlFor={`${base}-${i}`}>
                Answer {i + 1}
              </label>
              <input
                id={`${base}-${i}`}
                className="input"
                value={choice}
                aria-invalid={itemProblem(i) ? true : undefined}
                aria-describedby={itemProblem(i) ? `${base}-${i}-problem` : undefined}
                onChange={(event) => set(i, event.target.value)}
              />
              <button type="button" className="btn ghost" aria-label={`Remove answer ${i + 1}`} onClick={() => onChange(choices.filter((_, j) => j !== i))}>
                Remove
              </button>
              {itemProblem(i) && (
                <span className="dialog-error" id={`${base}-${i}-problem`}>
                  {itemProblem(i)}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      <div className="qn-ask__choice-buttons">
        <button type="button" className="btn" onClick={() => onChange(["Yes", "No"])}>
          Yes / No
        </button>
        <button type="button" className="btn" onClick={() => onChange([...choices, ""])}>
          Add an answer
        </button>
      </div>
      {listProblem && <span className="dialog-error">{listProblem}</span>}
    </fieldset>
  );
}

function ThreadsEditor({ threads, onChange, problems }: { threads: string[]; onChange(threads: string[]): void; problems: Problem[] }) {
  const [text, setText] = useState("");
  const [invalid, setInvalid] = useState<string | null>(null);
  const base = useId();
  const add = () => {
    const thread = text.trim();
    // A thread id is T3 Code's: any text without spaces or a slash.
    if (!thread || /[\s/]/.test(thread) || thread.length > 200) {
      setInvalid("A thread id has no spaces and no slash. Copy it from T3 Code.");
      return;
    }
    setInvalid(null);
    onChange([...threads, thread]);
    setText("");
  };
  const itemProblem = (i: number) => problems.find((p) => p.field === `threads[${i}]`)?.message;
  const listProblem = problems.find((p) => p.field === "threads")?.message;
  return (
    <fieldset className="dl-new__links">
      <legend className="dl-new__legend">
        Threads to tell <span className="dim">(optional)</span>
      </legend>
      <p className="dl-field__hint dim">
        T3 Code threads that wait on the answer. Each gets one message with it, sent from a computer of yours while “This computer carries out
        decisions” is on.
      </p>
      {threads.length > 0 && (
        <ul className="dl-new__link-list">
          {threads.map((thread, i) => (
            <li key={i}>
              <span className="mono">{thread}</span>
              <button type="button" className="btn ghost" aria-label={`Remove thread ${thread}`} onClick={() => onChange(threads.filter((_, j) => j !== i))}>
                Remove
              </button>
              {itemProblem(i) && <span className="dialog-error">{itemProblem(i)}</span>}
            </li>
          ))}
        </ul>
      )}
      <div className="qn-ask__thread-add">
        <label className="sr-only" htmlFor={`${base}-thread`}>
          Thread id
        </label>
        <input
          id={`${base}-thread`}
          className="input mono"
          placeholder="Thread id"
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
          Add thread
        </button>
      </div>
      {invalid && <span className="dialog-error">{invalid}</span>}
      {listProblem && <span className="dialog-error">{listProblem}</span>}
    </fieldset>
  );
}
