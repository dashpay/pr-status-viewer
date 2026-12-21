// The roadmap's forms, each a dialog on a desktop and a sheet on a phone:
// "New epic", "Edit" on an epic's page, and a category's own form ("New
// category", and "Edit" on a category's heading).
//
// An epic's form holds its title, its summary, its category (one the register
// has), its project, the version it is planned for (left empty, it is guessed
// from the milestone of its GitHub issue), its GitHub issue and its areas
// (Mobile, Platform, Core, as checkboxes: none checked means the area is
// guessed from its project, and what the person sets is held); editing adds
// where it stands. "Set version" on Goals is the version alone. Only
// what changed is sent, at the version the page shows. Every problem the
// backend returns is shown next to the field it names (`problems[].field`);
// the rest are listed above the buttons. A new epic's key is made once per
// form and sent with every try, so a retry never makes two.
//
// Nothing here is written to GitHub: an epic's GitHub issue is a reference.

import { useEffect, useId, useMemo, useState, type FormEvent, type ReactNode } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { toDecisionsError } from "../api";
import { EPIC_CHANGED_NOTICE, useDecisions } from "../state/store";
import type { Category, EpicChange, EpicStateKind, EpicView, IssueRef, NewEpic, Problem, RoadmapArea } from "../types";
import { ROADMAP_AREAS } from "../types";
import { AREAS_HINT, categoryNameFrom, EPIC_STATE_LABEL, EPIC_STATES, issueText, parseIssueInput, ROADMAP_AREA_LABEL } from "../lib/roadmapText";
import { VERSION_GUESSED, VERSION_HINT } from "../lib/goalText";
import { useOpenEpic } from "../useNav";
import { ROADMAP } from "../nav";
import { newIdempotencyKey } from "./NewDecisionDialog";
import "./ActionDialogs.css";
import "./OptionFields.css";
import "./NewDecisionDialog.css";
import "./EpicDialogs.css";

/** What a form shows of a failure: the problems by field, and one line for anything else. */
function useFailure() {
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  return {
    error,
    problems,
    of: (field: string) => problems.find((p) => p.field === field || p.field.startsWith(`${field}.`))?.message,
    set: (found: Problem[]) => {
      setError(null);
      setProblems(found);
    },
    failed: (err: unknown) => {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.code === "version_conflict" ? EPIC_CHANGED_NOTICE : failed.problems.length ? null : failed.message);
    },
  };
}

/** One labelled field with the backend's problem for it under it. */
function Field({ id, label, optional, problem, hint, children }: { id: string; label: string; optional?: boolean; problem?: string; hint?: string; children: ReactNode }) {
  return (
    <div className="dl-field">
      <label className="dialog-label" htmlFor={id}>
        {label} {optional && <span className="dim">(optional)</span>}
      </label>
      {children}
      {hint && <span className="dl-field__hint dim">{hint}</span>}
      {problem && (
        <span className="dialog-error" id={`${id}-problem`}>
          {problem}
        </span>
      )}
    </div>
  );
}

const invalid = (id: string, problem: string | undefined) => ({
  "aria-invalid": problem ? (true as const) : undefined,
  "aria-describedby": problem ? `${id}-problem` : undefined,
});

/** What the person typed for an epic. */
export interface EpicDraft {
  title: string;
  summary: string;
  category: string;
  project: string;
  issue: string;
  /** The version it is planned for, as typed. Empty for none. */
  release: string;
}

/** A version as it is sent: with no space at either end; null for nothing. The backend keeps one space between its words. */
const releaseOf = (text: string): string | null => text.trim() || null;

/** The versions other epics are planned for, set or guessed, to choose from: read with the roadmap, each once. */
function useKnownVersions(): string[] {
  const roadmap = useDecisions((s) => s.roadmap.view);
  const goals = useDecisions((s) => s.goals.view);
  return useMemo(() => {
    const found = new Set<string>();
    for (const view of [roadmap, goals]) {
      if (!view) continue;
      for (const epic of [...view.categories.flatMap((part) => part.epics), ...view.uncategorized]) if (epic.release) found.add(epic.release);
    }
    return [...found].sort();
  }, [roadmap, goals]);
}

/** The version field: free text, with the versions other epics are planned for to choose from. */
function VersionField({
  id,
  value,
  onChange,
  known,
  guessed,
  problem,
  autoFocus,
}: {
  id: string;
  value: string;
  onChange(value: string): void;
  known: readonly string[];
  /** The version guessed from its milestone, shown while the field is empty. */
  guessed?: string | null;
  problem?: string;
  autoFocus?: boolean;
}) {
  return (
    <Field id={id} label="Version" optional problem={problem} hint={guessed ? `${VERSION_HINT} Left empty: ${guessed}, ${VERSION_GUESSED}.` : VERSION_HINT}>
      <input
        id={id}
        className="input"
        list={`${id}-known`}
        placeholder={guessed ?? "Platform v5.2.0"}
        autoComplete="off"
        spellCheck={false}
        autoFocus={autoFocus}
        value={value}
        {...invalid(id, problem)}
        onChange={(event) => onChange(event.target.value)}
      />
      <datalist id={`${id}-known`}>
        {known.map((version) => (
          <option key={version} value={version} />
        ))}
      </datalist>
    </Field>
  );
}

/** The categories to choose from: read with the roadmap when no screen has read it yet. */
function useCategories(): Category[] {
  const view = useDecisions((s) => s.roadmap.view);
  const loaded = useDecisions((s) => s.roadmap.loaded);
  const loadRoadmap = useDecisions((s) => s.loadRoadmap);
  useEffect(() => {
    if (!loaded) void loadRoadmap();
  }, [loaded, loadRoadmap]);
  return useMemo(() => view?.categories.map((c) => c.category) ?? [], [view]);
}

/** The fields an epic's two forms share. */
function EpicFields({
  base,
  draft,
  onChange,
  categories,
  problemOf,
  guessed,
}: {
  base: string;
  draft: EpicDraft;
  onChange(draft: EpicDraft): void;
  categories: Category[];
  problemOf(field: string): string | undefined;
  /** The version guessed from its milestone, when the epic has one. */
  guessed?: string | null;
}) {
  const known = useKnownVersions();
  const id = (name: string) => `${base}-${name}`;
  const set = (patch: Partial<EpicDraft>) => onChange({ ...draft, ...patch });
  // A category the register no longer has can still be shown, and taken off.
  const unknown = draft.category && !categories.some((c) => c.name === draft.category);
  return (
    <>
      <Field id={id("title")} label="Title" problem={problemOf("title")}>
        <input id={id("title")} className="input" value={draft.title} {...invalid(id("title"), problemOf("title"))} onChange={(event) => set({ title: event.target.value })} />
      </Field>
      <Field id={id("summary")} label="Summary" optional problem={problemOf("summary")}>
        <textarea
          id={id("summary")}
          className="input dl-dialog__area"
          rows={3}
          value={draft.summary}
          {...invalid(id("summary"), problemOf("summary"))}
          onChange={(event) => set({ summary: event.target.value })}
        />
      </Field>
      <div className="dl-field-row">
        <Field id={id("category")} label="Category" problem={problemOf("category")}>
          <select id={id("category")} className="input dl-dialog__select" value={draft.category} {...invalid(id("category"), problemOf("category"))} onChange={(event) => set({ category: event.target.value })}>
            <option value="">No category</option>
            {unknown && <option value={draft.category}>{draft.category}</option>}
            {categories.map((category) => (
              <option key={category.name} value={category.name}>
                {category.title}
              </option>
            ))}
          </select>
        </Field>
        <Field id={id("project")} label="Project" optional problem={problemOf("project")}>
          <input
            id={id("project")}
            className="input"
            placeholder="owner/name"
            autoComplete="off"
            spellCheck={false}
            value={draft.project}
            {...invalid(id("project"), problemOf("project"))}
            onChange={(event) => set({ project: event.target.value })}
          />
        </Field>
      </div>
      <VersionField
        id={id("release")}
        value={draft.release}
        onChange={(release) => set({ release })}
        known={known}
        guessed={guessed}
        problem={problemOf("release")}
      />
      <Field
        id={id("anchor")}
        label="GitHub issue"
        optional
        problem={problemOf("anchor")}
        hint="The issue that is this epic, as owner/name#123 or its link. Only pointed at: nothing is written to GitHub."
      >
        <input
          id={id("anchor")}
          className="input"
          placeholder="owner/name#123"
          autoComplete="off"
          spellCheck={false}
          value={draft.issue}
          {...invalid(id("anchor"), problemOf("anchor"))}
          onChange={(event) => set({ issue: event.target.value })}
        />
      </Field>
    </>
  );
}

/** What only the form's own shape can get wrong: the project and the issue as they are typed. Every rule is the backend's. */
function readDraft(draft: EpicDraft): { problems: Problem[]; project: string | null; anchor: IssueRef | null } {
  const problems: Problem[] = [];
  const project = draft.project.trim();
  if (project && !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(project)) problems.push({ field: "project", message: "Write the project as owner/name." });
  const anchor = parseIssueInput(draft.issue);
  if (typeof anchor === "string") problems.push({ field: "anchor", message: anchor });
  return { problems, project: project || null, anchor: typeof anchor === "string" ? null : anchor };
}

const KNOWN = /^(title|summary|category|project|anchor|release)(\.|$)/;

function Problems({ error, problems }: { error: string | null; problems: Problem[] }) {
  if (!error && problems.length === 0) return null;
  return (
    <div role="alert" className="dl-new__problems">
      {error && <p className="dialog-error">{error}</p>}
      {problems.map((p, i) => (
        <p key={i} className="dialog-error">
          {p.message}
        </p>
      ))}
    </div>
  );
}

/** "New epic": made by hand, by the viewer. */
export function NewEpicDialog({ category, onClose }: { category?: string; onClose(): void }) {
  const createEpic = useDecisions((s) => s.createEpic);
  const openEpic = useOpenEpic();
  const categories = useCategories();
  const [key] = useState(newIdempotencyKey);
  const [draft, setDraft] = useState<EpicDraft>({ title: "", summary: "", category: category ?? "", project: "", issue: "", release: "" });
  const [areas, setAreas] = useState<RoadmapArea[]>([]);
  const [busy, setBusy] = useState(false);
  const failure = useFailure();
  const base = useId();

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const read = readDraft(draft);
    failure.set(read.problems);
    if (read.problems.length) return;
    const epic: NewEpic = {
      title: draft.title.trim(),
      summary: draft.summary.trim() || null,
      category: draft.category || null,
      project: read.project,
      anchor: read.anchor,
      // None checked: left out, and the area is guessed from the project.
      ...(areas.length ? { areas: inOrder(areas) } : {}),
      // Left empty: left out, and the version is guessed from the issue's milestone.
      ...(releaseOf(draft.release) ? { release: releaseOf(draft.release) } : {}),
    };
    setBusy(true);
    try {
      const view = await createEpic(key, epic);
      onClose();
      openEpic(view.epic.id, ROADMAP);
    } catch (err) {
      failure.failed(err);
      setBusy(false);
    }
  };

  return (
    <Dialog title="New epic" description="A larger piece of work on the team's roadmap. Its tasks stay on GitHub." onClose={onClose} size="md">
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog dl-new__body">
          <EpicFields base={base} draft={draft} onChange={setDraft} categories={categories} problemOf={failure.of} />
          <AreaChecks base={base} areas={areas} onChange={setAreas} problem={failure.of("areas")} />
          <Problems error={failure.error} problems={failure.problems.filter((p) => !KNOWN.test(p.field) && !p.field.startsWith("areas"))} />
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Making…" : "Make the epic"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** The areas a form holds, each once, in the order they are listed. */
function inOrder(areas: readonly RoadmapArea[]): RoadmapArea[] {
  return ROADMAP_AREAS.filter((area) => areas.includes(area));
}

/** The changes between an epic and what the form now holds: only the fields that differ. `areas` is left alone when not given. */
export function epicChanges(
  view: EpicView,
  draft: EpicDraft,
  state: EpicStateKind,
  project: string | null,
  anchor: IssueRef | null,
  areas?: readonly RoadmapArea[],
): EpicChange[] {
  const epic = view.epic;
  const changes: EpicChange[] = [];
  if (draft.title.trim() !== epic.title) changes.push({ field: "title", value: draft.title.trim() });
  const summary = draft.summary.trim() || null;
  if (summary !== epic.summary) changes.push({ field: "summary", value: summary });
  const category = draft.category || null;
  if (category !== epic.category) changes.push({ field: "category", value: category });
  if ((project ?? "").toLowerCase() !== (epic.project ?? "").toLowerCase()) changes.push({ field: "project", value: project });
  const before = epic.anchor ? issueText(epic.anchor).toLowerCase() : "";
  const after = anchor ? issueText(anchor).toLowerCase() : "";
  if (before !== after) changes.push({ field: "anchor", value: anchor });
  if (state !== epic.state.state) changes.push({ field: "state", value: state });
  if (releaseOf(draft.release) !== (epic.release ?? null)) changes.push({ field: "release", value: releaseOf(draft.release) });
  if (areas) {
    const chosen = inOrder(areas);
    if (chosen.join(",") !== inOrder(epic.areas ?? []).join(",")) changes.push({ field: "areas", value: chosen });
  }
  return changes;
}

/** The three areas as checkboxes. None checked: the area is guessed from the epic's project. */
function AreaChecks({ base, areas, onChange, problem }: { base: string; areas: RoadmapArea[]; onChange(areas: RoadmapArea[]): void; problem?: string }) {
  return (
    <fieldset className="dl-field rm-areas" aria-describedby={`${base}-areas-hint`}>
      <legend className="dialog-label">Areas</legend>
      <div className="rm-areas__list">
        {ROADMAP_AREAS.map((area) => (
          <label key={area} className="dl-check">
            <input
              type="checkbox"
              checked={areas.includes(area)}
              onChange={(event) => onChange(inOrder(event.target.checked ? [...areas, area] : areas.filter((held) => held !== area)))}
            />
            {ROADMAP_AREA_LABEL[area]}
          </label>
        ))}
      </div>
      <span className="dl-field__hint dim" id={`${base}-areas-hint`}>
        {AREAS_HINT}
      </span>
      {problem && <span className="dialog-error">{problem}</span>}
    </fieldset>
  );
}

/** "Edit" on an epic's page: its title, summary, category, project, state, GitHub issue and areas. */
export function EpicEditDialog({ view, onClose }: { view: EpicView; onClose(): void }) {
  const updateEpic = useDecisions((s) => s.updateEpic);
  const categories = useCategories();
  const epic = view.epic;
  const [draft, setDraft] = useState<EpicDraft>({
    title: epic.title,
    summary: epic.summary ?? "",
    category: epic.category ?? "",
    project: epic.project ?? "",
    issue: epic.anchor ? issueText(epic.anchor) : "",
    release: epic.release ?? "",
  });
  const [state, setState] = useState<EpicStateKind>(epic.state.state);
  const [areas, setAreas] = useState<RoadmapArea[]>(inOrder(epic.areas ?? []));
  const [busy, setBusy] = useState(false);
  const failure = useFailure();
  const base = useId();

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const read = readDraft(draft);
    failure.set(read.problems);
    if (read.problems.length) return;
    const changes = epicChanges(view, draft, state, read.project, read.anchor, areas);
    if (changes.length === 0) {
      onClose();
      return;
    }
    setBusy(true);
    try {
      await updateEpic(epic.id, epic.version, changes);
      onClose();
    } catch (err) {
      failure.failed(err);
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={`Edit ${epic.id}`}
      description="What you set here stays as you set it: nothing changes it automatically after."
      onClose={onClose}
      size="md"
    >
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog dl-new__body">
          <EpicFields base={base} draft={draft} onChange={setDraft} categories={categories} problemOf={failure.of} guessed={view.releaseGuessed ? view.release : null} />
          <Field id={`${base}-state`} label="Where it stands" problem={failure.of("state")}>
            <select id={`${base}-state`} className="input dl-dialog__select" value={state} onChange={(event) => setState(event.target.value as EpicStateKind)}>
              {EPIC_STATES.map((kind) => (
                <option key={kind} value={kind}>
                  {EPIC_STATE_LABEL[kind]}
                </option>
              ))}
            </select>
          </Field>
          <AreaChecks base={base} areas={areas} onChange={setAreas} problem={failure.of("areas")} />
          <Problems
            error={failure.error}
            problems={failure.problems.filter((p) => !KNOWN.test(p.field) && !p.field.startsWith("state") && !p.field.startsWith("areas"))}
          />
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Saving…" : "Save"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** "Set version" on Goals: the version an epic is planned for, and nothing else of it. */
export function SetVersionDialog({ view, known, onClose }: { view: EpicView; known: readonly string[]; onClose(): void }) {
  const updateEpic = useDecisions((s) => s.updateEpic);
  const epic = view.epic;
  const [release, setRelease] = useState(epic.release ?? "");
  const [busy, setBusy] = useState(false);
  const failure = useFailure();
  const base = useId();

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const wanted = releaseOf(release);
    if (wanted === (epic.release ?? null)) {
      onClose();
      return;
    }
    failure.set([]);
    setBusy(true);
    try {
      await updateEpic(epic.id, epic.version, [{ field: "release", value: wanted }]);
      onClose();
    } catch (err) {
      failure.failed(err);
      setBusy(false);
    }
  };

  return (
    <Dialog title={`Version of ${epic.id}`} description={epic.title} onClose={onClose} size="md">
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog dl-new__body">
          <VersionField
            id={`${base}-release`}
            value={release}
            onChange={setRelease}
            known={known}
            guessed={view.releaseGuessed ? view.release : null}
            problem={failure.of("release")}
            autoFocus
          />
          <Problems error={failure.error} problems={failure.problems.filter((p) => !p.field.startsWith("release"))} />
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Saving…" : "Save"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** A category's form: "New category", or "Edit" on a category's heading. Its short name is made from its title and never changes. */
export function CategoryDialog({ category, onClose }: { category?: Category; onClose(): void }) {
  const putCategory = useDecisions((s) => s.putCategory);
  const [title, setTitle] = useState(category?.title ?? "");
  const [summary, setSummary] = useState(category?.summary ?? "");
  const [busy, setBusy] = useState(false);
  const failure = useFailure();
  const base = useId();
  const name = category?.name ?? categoryNameFrom(title);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!name) {
      failure.set([{ field: "title", message: "Give the category a title with letters or digits in it." }]);
      return;
    }
    failure.set([]);
    setBusy(true);
    try {
      await putCategory(name, { title: title.trim(), summary: summary.trim() || null });
      onClose();
    } catch (err) {
      failure.failed(err);
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={category ? `Edit the category ${category.title}` : "New category"}
      description="A name epics are grouped under on the roadmap, such as PQAI."
      onClose={onClose}
      size="md"
    >
      <form className="dl-dialog-form" onSubmit={(event) => void submit(event)} noValidate>
        <div className="dialog-body dl-dialog dl-new__body">
          <Field id={`${base}-title`} label="Title" problem={failure.of("title")} hint={name ? `Its short name is ${name}.` : undefined}>
            <input id={`${base}-title`} className="input" value={title} {...invalid(`${base}-title`, failure.of("title"))} onChange={(event) => setTitle(event.target.value)} />
          </Field>
          <Field id={`${base}-summary`} label="Summary" optional problem={failure.of("summary")}>
            <textarea
              id={`${base}-summary`}
              className="input dl-dialog__area"
              rows={3}
              value={summary}
              {...invalid(`${base}-summary`, failure.of("summary"))}
              onChange={(event) => setSummary(event.target.value)}
            />
          </Field>
          <Problems error={failure.error} problems={failure.problems.filter((p) => p.field !== "title" && p.field !== "summary")} />
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Saving…" : category ? "Save" : "Make the category"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
