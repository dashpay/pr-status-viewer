// "Agent" on an expectation's page: the viewer can have a T3 Code thread
// work on something that is expected of them. The section says which
// threads were started for it from here, and "Task an agent" opens a small
// form: the T3 Code project to start the thread in, and a note for the
// agent. The project is one of this computer's, or one of the T3 Code on
// another computer when PR Status is connected to it with a sign-in that
// can start threads.
//
// It is offered only in the desktop app, only for an open expectation that
// is expected of the viewer (or of a team they answer for), and only while
// there is a project to start a thread in. Starting one needs "This
// computer carries out decisions": with that off the form says so and its
// button is not usable. Every rule is the backend's
// (`runner/expectations.rs`). The thread may make the viewer's moves on that
// one expectation, and the form says so before it is started.

import { useEffect, useId, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { relativeAgo, exactLocal } from "../../lib/format";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { toDecisionsError } from "../api";
import { answersFor, isOpenExpectation } from "../lib/expectationText";
import { sameLogin } from "../lib/text";
import { useDecisions } from "../state/store";
import type {
  Expectation,
  ExpectationTasking,
  ExpectationView,
  OtherComputerChoice,
  OtherProjectChoice,
  Problem,
  T3ProjectChoice,
  TaskTarget,
  TaskedThread,
} from "../types";
import "./ActionDialogs.css";
import "./OptionFields.css";
import "./TaskAgent.css";

export const TASK_NEEDS_RUNNER = "Turn on “This computer carries out decisions” in the Decisions settings to start a thread.";
export const TASK_STARTED = "A thread is working on it in T3 Code. Its last message will say what is left for you.";
/** The group of this computer's projects in the list. */
export const THIS_COMPUTER = "This computer";

/** A project folder's own name: the last part of its path. */
export function folderName(root: string): string {
  const parts = root.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? root;
}

/** A project as the list offers it: its repository with the folder, or the folder alone. */
export function projectLabel(project: Pick<T3ProjectChoice, "root" | "repo">): string {
  return project.repo ? `${project.repo} (${project.root})` : project.root;
}

/** One project to choose: which T3 Code it is in, and what a request names it by. */
export interface ProjectOption {
  on: TaskTarget;
  /** The folder on this computer, or T3 Code's id of the project on the other one. */
  project: string;
  /** The select's value: the two together, so a folder and an id never collide. */
  value: string;
  label: string;
  repo: string | null;
}

const valueOf = (on: TaskTarget, project: string) => `${on}:${project}`;

/** Every project a thread can be started in: this computer's first, then the other computer's. */
export function projectOptions(tasking: Pick<ExpectationTasking, "projects" | "other">): ProjectOption[] {
  const here = (tasking.projects ?? []).map(
    (p): ProjectOption => ({ on: "thisComputer", project: p.root, value: valueOf("thisComputer", p.root), label: projectLabel(p), repo: p.repo }),
  );
  const there = (tasking.other?.projects ?? []).map(
    (p: OtherProjectChoice): ProjectOption => ({ on: "otherComputer", project: p.id, value: valueOf("otherComputer", p.id), label: projectLabel(p), repo: p.repo }),
  );
  return [...here, ...there];
}

/**
 * The project the form starts on: the first that is a clone of the
 * expectation's repository, else of a repository it is about, else the only
 * one there is. This computer's come first. "" when none of those: the
 * person chooses.
 */
export function suggestedProject(e: Pick<Expectation, "project" | "about">, options: readonly ProjectOption[]): string {
  const wanted = [e.project, ...e.about.map((a) => (a.kind === "decision" ? null : a.repo))].filter((repo): repo is string => !!repo);
  for (const repo of wanted) {
    const found = options.find((o) => o.repo?.toLowerCase() === repo.toLowerCase());
    if (found) return found.value;
  }
  return options.length === 1 ? options[0].value : "";
}

/** One started thread, as a sentence. */
export function startedText(task: TaskedThread, now: number): string {
  const when = relativeAgo(task.startedAt, now) ?? "earlier";
  const where = task.environment ? `${folderName(task.project)} on ${task.environment}` : folderName(task.project);
  return task.thread
    ? `Thread ${task.thread} was started ${when} in ${where}.`
    : `A thread may have been started ${when} in ${where}. Look in T3 Code ${task.environment ? "there " : ""}before you start another.`;
}

export function TaskAgent({ view }: { view: ExpectationView }) {
  const offered = useDecisions((s) => s.features.taskExpectation && s.mode === "app");
  const me = useDecisions((s) => s.me?.login ?? null);
  const read = useDecisions((s) => s.expectationTasking);
  const isPhone = useIsPhone();
  const now = useNow();
  const titleId = useId();
  const [tasking, setTasking] = useState<ExpectationTasking | null>(null);
  const [open, setOpen] = useState(false);
  // Goes up when a thread was started, so that the list is read again.
  const [reads, setReads] = useState(0);

  const e = view.expectation;
  // What acts in T3 Code is the desktop app's, and the work is whoever's it is expected of.
  const can = offered && !isPhone && sameLogin(answersFor(e.expectedOf), me) && isOpenExpectation(e.state);

  useEffect(() => {
    if (!can) {
      setTasking(null);
      return;
    }
    let live = true;
    read(e.id)
      .then((found) => live && setTasking(found))
      // Nothing to offer: the section is not shown.
      .catch(() => live && setTasking(null));
    return () => {
      live = false;
    };
  }, [can, e.id, read, reads]);

  const options = tasking ? projectOptions(tasking) : [];
  if (!can || !tasking || options.length === 0) return null;

  return (
    <section className="dl-section ex-agent" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Agent
      </h3>
      {tasking.started.length === 0 ? (
        <p className="dim ex-none">Have a T3 Code thread work on it. It can report it as done for you.</p>
      ) : (
        <ul className="ex-plain">
          {tasking.started.map((task, i) => (
            <li key={`${task.thread ?? "unclear"}-${i}`} className="selectable" title={exactLocal(task.startedAt) ?? undefined}>
              {startedText(task, now)}
            </li>
          ))}
        </ul>
      )}
      <button type="button" className="btn ex-add" aria-haspopup="dialog" onClick={() => setOpen(true)}>
        Task an agent
      </button>
      {open && (
        <TaskAgentDialog
          expectation={e}
          options={options}
          other={tasking.other}
          startedBefore={tasking.started.length > 0}
          onStarted={() => setReads((n) => n + 1)}
          onClose={() => setOpen(false)}
        />
      )}
    </section>
  );
}

function TaskAgentDialog({
  expectation,
  options,
  other,
  startedBefore,
  onStarted,
  onClose,
}: {
  expectation: Expectation;
  options: readonly ProjectOption[];
  /** The T3 Code on another computer, when one can be started in or was meant to be. */
  other: OtherComputerChoice | null;
  /** A thread was already started for it from this computer. */
  startedBefore: boolean;
  onStarted(): void;
  onClose(): void;
}) {
  const task = useDecisions((s) => s.taskExpectation);
  const runner = useDecisions((s) => s.runner);
  const loadRunner = useDecisions((s) => s.loadRunner);
  const [project, setProject] = useState(() => suggestedProject(expectation, options));
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  // Where the thread was started, once one was.
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  // What the start button said when the form opened: a thread started from it must not rename it.
  const [another] = useState(startedBefore);
  const base = useId();

  // Whether a thread can be started is the runner's own setting.
  useEffect(() => {
    if (!runner) void loadRunner();
  }, [runner, loadRunner]);
  const runnerOn = runner?.enabled === true;

  const here = options.filter((o) => o.on === "thisComputer");
  const there = options.filter((o) => o.on === "otherComputer");
  const chosen = options.find((o) => o.value === project);

  const id = (name: string) => `${base}-${name}`;
  const problemOf = (field: string) => problems.find((p) => p.field === field)?.message;
  const others = problems.filter((p) => p.field !== "project" && p.field !== "note");
  const problemLine = (field: string) =>
    problemOf(field) ? (
      <span className="dialog-error" id={`${id(field)}-problem`}>
        {problemOf(field)}
      </span>
    ) : null;
  const described = (field: string, hint = true) =>
    [hint ? `${id(field)}-hint` : null, problemOf(field) ? `${id(field)}-problem` : null].filter(Boolean).join(" ") || undefined;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !runnerOn) return;
    // Only what the request's own shape cannot carry is said here; every rule is the backend's.
    const local: Problem[] = chosen ? [] : [{ field: "project", message: "Choose the project to start the thread in." }];
    setError(null);
    setProblems(local);
    if (!chosen) return;
    setBusy(true);
    try {
      await task({ id: expectation.id, on: chosen.on, project: chosen.project, note: note.trim() });
      setDone(chosen.on === "otherComputer" && other ? other.label : THIS_COMPUTER);
      onStarted();
    } catch (err) {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.problems.length ? null : failed.message);
      // A thread may run although the start gave no clear answer: the list says so.
      onStarted();
    } finally {
      setBusy(false);
    }
  };

  const title = `Task an agent with ${expectation.id}`;
  if (done) {
    return (
      <Dialog title={title} onClose={onClose} size="md">
        <div className="dialog-body">
          <p className="ex-agent__started" role="status">
            {done === THIS_COMPUTER ? TASK_STARTED : `${TASK_STARTED} It runs on ${done}.`}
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

  const option = (o: ProjectOption) => (
    <option key={o.value} value={o.value}>
      {o.label}
    </option>
  );
  return (
    <Dialog
      title={title}
      description="Starts one T3 Code thread. It does the part an agent can do, and may make your moves on this expectation: report it as done, offer another date, agree, ask or say why. It never declines for you."
      onClose={onClose}
      size="md"
    >
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog ex-agent-form">
          <p className="ex-agent__what selectable">{expectation.what}</p>
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("project")}>
              T3 Code project
            </label>
            <select
              id={id("project")}
              className="input dl-dialog__select"
              value={project}
              aria-invalid={problemOf("project") ? true : undefined}
              aria-describedby={described("project")}
              onChange={(event) => setProject(event.target.value)}
            >
              <option value="">Choose a project</option>
              {/* Grouped by computer only when there is more than one to choose between. */}
              {other && there.length > 0 ? (
                <>
                  {here.length > 0 && <optgroup label={THIS_COMPUTER}>{here.map(option)}</optgroup>}
                  <optgroup label={other.label}>{there.map(option)}</optgroup>
                </>
              ) : (
                here.map(option)
              )}
            </select>
            <span className="dl-field__hint dim" id={`${id("project")}-hint`}>
              {chosen?.on === "otherComputer" && other
                ? `The thread runs on ${other.label}, in a new worktree of this project. The level you approved PR Status at there is the most it may do.`
                : "The thread gets a new worktree of this project, from its default branch."}
            </span>
            {problemLine("project")}
          </div>
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("note")}>
              Note for the agent <span className="dim">(optional)</span>
            </label>
            <textarea
              id={id("note")}
              className="input dl-dialog__area"
              rows={3}
              value={note}
              aria-invalid={problemOf("note") ? true : undefined}
              aria-describedby={described("note")}
              onChange={(event) => setNote(event.target.value)}
            />
            <span className="dl-field__hint dim" id={`${id("note")}-hint`}>
              What to do first, what to leave alone, or anything the expectation does not say.
            </span>
            {problemLine("note")}
          </div>
          {other?.message && (
            <p className="dl-field__hint dim" role="note">
              {other.label} is not offered: {other.message}
            </p>
          )}
          {another && (
            <p className="dl-field__hint dim" role="note">
              A thread was already started for this from this computer. This starts another one.
            </p>
          )}
          {!runnerOn && runner && (
            <p className="dl-field__hint" role="note" id={id("runner")}>
              {TASK_NEEDS_RUNNER}
            </p>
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
          <button type="submit" className="btn primary" disabled={busy || !runnerOn} aria-describedby={!runnerOn && runner ? id("runner") : undefined}>
            {busy ? "Starting…" : another ? "Start another thread" : "Start thread"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
