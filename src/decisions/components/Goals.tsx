// Goals: the roadmap by version. Read from the team's register, so it is the
// same in the desktop app, on a phone and on the service's web page.
//
// A bar with the area (every area, Mobile, Platform or Core: the choice the
// Roadmap screen remembers too), the category (every category, or one) and how
// many versions there are. Then one section per version, in the backend's
// order: its name ("Platform v5.2.0"), how far it has got and how many of its
// epics are done; and under it one line per epic: its title, where it stands
// when it is not open, how far it has got with a meter ("62% done · 3 left"),
// and what is in its way, only when something is. Last, "No version yet": the
// epics nobody planned for a version.
//
// A press on an epic's line shows its tasks under it, and hides them again:
// what is left, then what is done, then what was dropped, each an issue or a
// pull request that opens on GitHub or a decision, a question or an
// expectation that opens its page here. Under the tasks: "Open epic" (its page
// has "What's left?", QA, what is in its way and everything else about it) and
// "Set version".
//
// Nothing here works a figure or an order out. Which version an epic is in,
// the order of the versions and of their epics, and every share are the
// backend's (`RoadmapView.releases`, `EpicView.percent`); an epic's tasks and
// their order are too (`EpicView.tasks`, read when the epic is opened). It is
// read again whenever the roadmap, a decision, a question or an expectation
// changes. Without the team's service it says so in one line.

import { memo, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { useNow } from "../../lib/useNow";
import { GOALS } from "../nav";
import { ROADMAP_NEEDS_SERVICE, useDecisions } from "../state/store";
import type { EpicItem, EpicView, PartItem, ReleaseView, RoadmapArea, RoadmapView } from "../types";
import { ROADMAP_AREAS } from "../types";
import { useOpenDecision, useOpenEpic, useOpenExpectation, useOpenQuestion } from "../useNav";
import { ALL_AREAS_LABEL, ROADMAP_AREA_LABEL, inTheWayText, itemUrl } from "../lib/roadmapText";
import {
  ALL_CATEGORIES_LABEL,
  LOADING_TASKS,
  NO_WORK_LISTED,
  TASKS_NOT_SENT,
  TASK_PART_LABEL,
  VERSIONS_NOT_SENT,
  epicProgressText,
  epicVersionText,
  noVersionsText,
  percentText,
  shortItemText,
  taskLabel,
  taskParts,
  taskStateText,
  versionCountText,
  versionEpicsText,
  versionTitle,
} from "../lib/goalText";
import { SetVersionDialog } from "./EpicDialogs";
import { EmptyLine, onRowKeys, Toolbar } from "./ListParts";
import { EpicStatePill } from "./Marks";
import { ExternalLink } from "./PrLine";
import "./DecisionRow.css";
import "./Goals.css";

/** Every epic of a roadmap read, by its id: the versions name their epics by id. */
function epicsById(view: RoadmapView): Map<string, EpicView> {
  const found = new Map<string, EpicView>();
  for (const part of view.categories) for (const epic of part.epics) found.set(epic.epic.id, epic);
  for (const epic of view.uncategorized) found.set(epic.epic.id, epic);
  return found;
}

export function Goals() {
  const goals = useDecisions((s) => s.goals);
  const area = useDecisions((s) => s.roadmap.area);
  const load = useDecisions((s) => s.loadGoals);
  const setArea = useDecisions((s) => s.setRoadmapArea);
  const setCategory = useDecisions((s) => s.setGoalsCategory);
  const changes = useDecisions((s) => s.roadmapChanges);
  const areaId = useId();
  const categoryId = useId();
  const category = goals.category;

  // Read when the screen opens, and again whenever something it shows may have changed, or what it is asked for does.
  useEffect(() => {
    void load();
  }, [load, changes, area, category]);

  const view = goals.view;
  const epics = useMemo(() => (view ? epicsById(view) : new Map<string, EpicView>()), [view]);
  const shown = view != null && !goals.unavailable && !goals.error;
  const categories = view?.categories.map((part) => part.category) ?? [];
  // A category with no epic in the area shown is not listed by the backend: its title is kept from when it was.
  const titles = useRef(new Map<string, string>());
  for (const held of categories) titles.current.set(held.name, held.title);
  const categoryTitle = category ? (titles.current.get(category) ?? category) : null;
  // The versions other epics are planned for, to choose from when one is set.
  const known = useMemo(() => (view?.releases ?? []).flatMap((release) => (release.release ? [release.release] : [])), [view]);

  let body: ReactNode;
  if (goals.unavailable) body = <EmptyLine>{ROADMAP_NEEDS_SERVICE}</EmptyLine>;
  else if (goals.error) body = <EmptyLine>{goals.error}</EmptyLine>;
  else if (!view) body = <EmptyLine>Loading goals…</EmptyLine>;
  else if (!view.releases) body = <EmptyLine>{VERSIONS_NOT_SENT}</EmptyLine>;
  else if (view.releases.length === 0) body = <EmptyLine>{noVersionsText(area, categoryTitle)}</EmptyLine>;
  else body = view.releases.map((release) => <Version key={release.release ?? ""} release={release} epics={epics} known={known} />);

  return (
    <section className="dl-screen" aria-label="Goals" onKeyDown={onRowKeys}>
      <Toolbar>
        <label className="sr-only" htmlFor={areaId}>
          Area
        </label>
        <select
          id={areaId}
          className="input gl-pick"
          value={area ?? ""}
          onChange={(event) => void setArea((event.target.value || null) as RoadmapArea | null)}
        >
          <option value="">{ALL_AREAS_LABEL}</option>
          {ROADMAP_AREAS.map((choice) => (
            <option key={choice} value={choice}>
              {ROADMAP_AREA_LABEL[choice]}
            </option>
          ))}
        </select>
        <label className="sr-only" htmlFor={categoryId}>
          Category
        </label>
        <select id={categoryId} className="input gl-pick" value={category ?? ""} onChange={(event) => setCategory(event.target.value || null)}>
          <option value="">{ALL_CATEGORIES_LABEL}</option>
          {/* The one chosen stays when the backend no longer lists it, so it can be changed. */}
          {category && !categories.some((held) => held.name === category) && <option value={category}>{categoryTitle}</option>}
          {categories.map((choice) => (
            <option key={choice.name} value={choice.name}>
              {choice.title}
            </option>
          ))}
        </select>
        {shown && view.releases && <span className="dim">{versionCountText(view.releases.filter((release) => release.release != null).length)}</span>}
      </Toolbar>
      {body}
    </section>
  );
}

/** One version: its name, how far it has got, and its epics. */
function Version({ release, epics, known }: { release: ReleaseView; epics: Map<string, EpicView>; known: string[] }) {
  const titleId = useId();
  // The epics with no version are not one piece of work: only how many of them are done is said.
  const share = release.release == null ? null : percentText(release.percent);
  return (
    <section className="gl-version" aria-labelledby={titleId}>
      <header className="gl-version__head">
        <h3 className="gl-version__title" id={titleId}>
          {versionTitle(release)}
        </h3>
        {share && <span className="gl-version__share">{share}</span>}
        <span className="gl-version__epics dim">{versionEpicsText(release)}</span>
      </header>
      <div className="gl-epics">
        {release.epics.map((id) => {
          const view = epics.get(id);
          return view ? <EpicLine key={id} view={view} known={known} /> : null;
        })}
      </div>
    </section>
  );
}

/** One epic: a line that says how far it has got, and its tasks under it once it is pressed. */
const EpicLine = memo(function EpicLine({ view, known }: { view: EpicView; known: string[] }) {
  const [open, setOpen] = useState(false);
  const base = useId();
  const epic = view.epic;
  const progress = epicProgressText(view);
  const way = inTheWayText(view);
  return (
    <div className="gl-epic">
      <button
        type="button"
        id={`${base}-line`}
        className="dl-row gl-epic__line"
        data-dl-row={epic.id}
        aria-expanded={open}
        aria-controls={open ? `${base}-tasks` : undefined}
        onClick={() => setOpen((was) => !was)}
      >
        {/* The spaces between parts keep the line's accessible name readable; the layout ignores them. */}
        <span className="gl-epic__name">
          <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true" className="gl-epic__chevron">
            <path d="M3.5 2 L7 5 L3.5 8" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          <span className="gl-epic__title">{epic.title}</span> {epic.state.state !== "open" && <EpicStatePill state={epic.state.state} />}{" "}
          {way && <span className="gl-epic__way">{way}</span>}
        </span>{" "}
        <span className="gl-epic__progress">
          {view.percent != null && (
            <span className="meter gl-epic__meter" aria-hidden="true">
              <span className="fill" style={{ width: `${view.percent}%` }} />
            </span>
          )}
          {progress && <span className={view.percent == null ? "gl-epic__share dim" : "gl-epic__share"}>{progress}</span>}
        </span>
      </button>
      {open && <Tasks id={`${base}-tasks`} labelledBy={`${base}-line`} view={view} known={known} />}
    </div>
  );
});

/** Opens what a task is: a decision, a question or an expectation on its page here. An issue or a pull request is a link. */
function useOpenItem(): (item: EpicItem) => void {
  const openDecision = useOpenDecision();
  const openQuestion = useOpenQuestion();
  const openExpectation = useOpenExpectation();
  return (item) => {
    if (item.kind === "decision") openDecision(item.decision, GOALS);
    else if (item.kind === "question") openQuestion(item.question, GOALS);
    else if (item.kind === "expectation") openExpectation(item.expectation, GOALS);
  };
}

/** An opened epic: its tasks as the backend ordered them, then "Open epic" and "Set version". */
function Tasks({ id, labelledBy, view, known }: { id: string; labelledBy: string; view: EpicView; known: string[] }) {
  const epic = view.epic;
  const load = useDecisions((s) => s.loadEpic);
  const changes = useDecisions((s) => s.roadmapChanges);
  const one = useDecisions((s) => s.epics[epic.id]);
  const missing = useDecisions((s) => s.epicMissing[epic.id]);
  const openEpic = useOpenEpic();
  const [setting, setSetting] = useState(false);
  const version = epicVersionText(view);

  // Its tasks come with the answer about this one epic: read when it is opened, and again when the roadmap changes.
  useEffect(() => {
    void load(epic.id);
  }, [load, epic.id, changes]);

  let body: ReactNode;
  if (!one) body = <p className="gl-tasks__note dim">{missing ?? LOADING_TASKS}</p>;
  else if (!one.tasks) body = <p className="gl-tasks__note dim">{TASKS_NOT_SENT}</p>;
  else if (one.tasks.length === 0) body = <p className="gl-tasks__note dim">{NO_WORK_LISTED}</p>;
  else body = taskParts(one.tasks).map(({ part, tasks }, index) => <TaskPartList key={`${part}:${index}`} title={TASK_PART_LABEL[part]} tasks={tasks} />);

  return (
    <div id={id} className="gl-tasks" role="region" aria-labelledby={labelledBy}>
      {body}
      <div className="gl-tasks__foot">
        <button type="button" className="btn" onClick={() => openEpic(epic.id, GOALS)}>
          Open epic
        </button>
        <button type="button" className="btn ghost" aria-haspopup="dialog" onClick={() => setSetting(true)}>
          {version ? "Change version" : "Set version"}
        </button>
        {version && view.releaseGuessed && <span className="gl-tasks__version dim">{version}</span>}
      </div>
      {setting && <SetVersionDialog view={view} known={known} onClose={() => setSetting(false)} />}
    </div>
  );
}

/** One part of an epic's tasks: "Left 3", then each task. */
function TaskPartList({ title, tasks }: { title: string; tasks: PartItem[] }) {
  const titleId = useId();
  const openItem = useOpenItem();
  const now = useNow();
  return (
    <div className="gl-part" role="group" aria-labelledby={titleId}>
      <h4 className="gl-part__title" id={titleId}>
        {title} <span className="dl-fold__count">{tasks.length}</span>
      </h4>
      <ul className="gl-part__tasks">
        {tasks.map((task) => {
          const url = itemUrl(task.item);
          const short = shortItemText(task.item);
          return (
            <li key={short} className="gl-task">
              {url ? (
                <ExternalLink href={url} className="mono gl-task__ref">
                  <span className="sr-only">{taskLabel(task)}</span>
                  <span aria-hidden="true">{short}</span>
                </ExternalLink>
              ) : (
                <button type="button" className="dl-textlink mono gl-task__ref" aria-label={taskLabel(task)} onClick={() => openItem(task.item)}>
                  {short}
                </button>
              )}{" "}
              {task.title && <span className="gl-task__title selectable">{task.title}</span>}{" "}
              <span className={`gl-task__state ${task.state}`}>{taskStateText(task, now)}</span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
