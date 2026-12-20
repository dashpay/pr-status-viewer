// The Roadmap: the team's epics, grouped by category. Epics and categories
// are records in the team's decisions register; the tasks themselves stay on
// GitHub, and nothing here is ever written to GitHub.
//
// A switch between the open epics and the closed ones (done or dropped), and
// the area to show (every area, Mobile, Platform or Core: remembered between
// runs), then one section per category in the order of their titles, each
// with its areas and one line of how far it has got, its summary, how many
// epics it holds and the way to edit or remove it, and last "No category".
// The backend lays all of it out: which epics are in which section, their
// order, what is in each one's way, each one's areas and what each section
// adds up to (`rollup`), counting every epic whatever the switch shows.
//
// Under the bar, one line says what the automatic grouping last did, as the
// backend's `lastGrouping` has it: who ran it and when, what it made, joined,
// left alone and skipped, with the thread's notes and the reasons behind
// "Details". The notes are shown as plain text, never as markup. In the
// desktop app the line also holds "Group now", which is disabled, with the
// reason beside it, whenever a run cannot start.
//
// It is read again on every change of the roadmap, and on every change of a
// decision, a question or an expectation, because what is in an epic's way
// comes from those. When the team's service is not connected the screen says
// so in one line.

import { useEffect, useId, useState, type ReactNode } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { toDecisionsError } from "../api";
import { ROADMAP_NEEDS_SERVICE, useDecisions } from "../state/store";
import type { Category, EpicView, LastGrouping, RoadmapArea, Rollup } from "../types";
import { ROADMAP_AREAS } from "../types";
import { useOpenEpic } from "../useNav";
import { ROADMAP } from "../nav";
import {
  ALL_AREAS_LABEL,
  ROADMAP_AREA_LABEL,
  areasText,
  groupNowBlocked,
  groupingLeftOutLines,
  groupingLine,
  groupingSkipLines,
  rollupText,
} from "../lib/roadmapText";
import { countText } from "../lib/text";
import { EpicRow } from "./EpicRow";
import { EmptyLine, onRowKeys, Toolbar } from "./ListParts";
import { QaOnCategory, TestEverythingButton } from "./QaLazy";
import { WhatsLeftOnCategory } from "./WhatsLeftLazy";
import "./Roadmap.css";

export function Roadmap() {
  const roadmap = useDecisions((s) => s.roadmap);
  const load = useDecisions((s) => s.loadRoadmap);
  const setArea = useDecisions((s) => s.setRoadmapArea);
  const changes = useDecisions((s) => s.roadmapChanges);
  const areaId = useId();
  const setDialog = useDecisions((s) => s.setDialog);
  const openEpic = useOpenEpic();
  const [removing, setRemoving] = useState<Category | null>(null);

  // Read it when the screen opens, and again whenever something it shows may have changed, or the area does.
  useEffect(() => {
    void load();
  }, [load, changes, roadmap.area]);

  const go = (id: string) => openEpic(id, ROADMAP);
  const closed = roadmap.show === "closed";
  const view = roadmap.view;
  const total = view ? view.uncategorized.length + view.categories.reduce((n, c) => n + c.epics.length, 0) : 0;

  let body;
  if (roadmap.unavailable) body = <EmptyLine>{ROADMAP_NEEDS_SERVICE}</EmptyLine>;
  else if (roadmap.error) body = <EmptyLine>{roadmap.error}</EmptyLine>;
  else if (!view) body = <EmptyLine>Loading the roadmap…</EmptyLine>;
  else if (total === 0 && view.categories.length === 0) {
    const none = roadmap.area
      ? `No epic is in ${ROADMAP_AREA_LABEL[roadmap.area]}${closed ? " that is done or dropped" : ""}.`
      : closed
        ? "No epic is done or dropped yet."
        : "The roadmap has no epic yet.";
    body = <EmptyLine>{none}</EmptyLine>;
  } else {
    body = (
      <>
        {view.categories.map((entry) => (
          <CategorySection
            key={entry.category.name}
            title={entry.category.title}
            summary={entry.category.summary}
            byMachine={entry.category.madeBy.kind === "machine"}
            epics={entry.epics}
            rollup={entry.rollup}
            empty={closed ? "No epic in this category is done or dropped." : "No open epic in this category."}
            onOpen={go}
            onEdit={() => setDialog({ kind: "category", category: entry.category })}
            onRemove={() => setRemoving(entry.category)}
            whatsLeft={<WhatsLeftOnCategory category={entry.category.name} title={entry.category.title} />}
            qa={<QaOnCategory category={entry.category.name} title={entry.category.title} />}
          />
        ))}
        {view.uncategorized.length > 0 && (
          <CategorySection
            title="No category"
            summary={null}
            byMachine={false}
            epics={view.uncategorized}
            rollup={view.uncategorizedRollup}
            empty=""
            onOpen={go}
          />
        )}
      </>
    );
  }

  return (
    <section className="dl-screen" aria-label="Roadmap" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          roadmap.unavailable ? undefined : (
            <>
              {!closed && <TestEverythingButton area={roadmap.area} />}
              <button type="button" className="btn" onClick={() => setDialog({ kind: "category" })}>
                New category
              </button>
              <button type="button" className="btn" onClick={() => setDialog({ kind: "newEpic" })}>
                New epic
              </button>
            </>
          )
        }
      >
        <div className="seg rm-list__seg" role="group" aria-label="Which epics">
          <button type="button" aria-pressed={!closed} onClick={() => void load("open")}>
            Open
          </button>
          <button type="button" aria-pressed={closed} onClick={() => void load("closed")}>
            Closed
          </button>
        </div>
        <label className="sr-only" htmlFor={areaId}>
          Area
        </label>
        <select
          id={areaId}
          className="input rm-list__area"
          value={roadmap.area ?? ""}
          onChange={(event) => void setArea((event.target.value || null) as RoadmapArea | null)}
        >
          <option value="">{ALL_AREAS_LABEL}</option>
          {ROADMAP_AREAS.map((area) => (
            <option key={area} value={area}>
              {ROADMAP_AREA_LABEL[area]}
            </option>
          ))}
        </select>
        {view && !roadmap.unavailable && !roadmap.error && (
          <span className="dim">
            {countText(total, "epic", "epics")} {closed ? "closed" : "open"}
          </span>
        )}
      </Toolbar>
      {/* A service older than the grouping sends no `lastGrouping` at all. */}
      {view && !roadmap.unavailable && !roadmap.error && <GroupingLine last={view.lastGrouping ?? null} />}
      {body}
      {removing && <RemoveCategoryDialog category={removing} onClose={() => setRemoving(null)} />}
    </section>
  );
}

/**
 * What the automatic grouping last did, and "Group now" in the desktop app.
 * Everything it says is the backend's `lastGrouping`; nothing is worked out
 * here but the words. Nothing is shown where there was never a run and none
 * can be started.
 */
function GroupingLine({ last }: { last: LastGrouping | null }) {
  const now = useNow();
  const me = useDecisions((s) => s.me?.login ?? null);
  const canGroup = useDecisions((s) => s.features.groupRoadmap);
  const runner = useDecisions((s) => s.runner);
  const loadRunner = useDecisions((s) => s.loadRunner);
  const groupNow = useDecisions((s) => s.groupRoadmapNow);
  const isPhone = useIsPhone();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const whyId = useId();
  // Only the desktop app starts a run: a phone and the web page never act in T3 Code.
  const offer = canGroup && !isPhone;

  // Whether a run can start is the runner's own settings.
  useEffect(() => {
    if (offer && !runner) void loadRunner();
  }, [offer, runner, loadRunner]);

  if (!last && !offer) return null;
  const blocked = offer ? groupNowBlocked(last, runner, now) : null;
  const start = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await groupNow();
    } catch (e) {
      setError(toDecisionsError(e).message);
    } finally {
      setBusy(false);
    }
  };
  const state = last?.state;
  return (
    <div className="rm-grouping" role="group" aria-label="Automatic grouping">
      <div className="rm-grouping__main">
        <p className="rm-grouping__line">{last ? groupingLine(last, now, me) : "The roadmap has not been grouped automatically yet."}</p>
        {last && (
          <details className="rm-grouping__details">
            <summary>Details</summary>
            <div className="rm-grouping__body">
              {state?.state === "done" && state.notes && <p className="rm-grouping__notes selectable">{state.notes}</p>}
              {state?.state === "done" && groupingSkipLines(state.outcome.skipped).length > 0 && (
                <>
                  <p className="rm-grouping__head">Skipped, and why</p>
                  <ul className="rm-grouping__list">
                    {groupingSkipLines(state.outcome.skipped).map((line) => (
                      <li key={line}>{line}</li>
                    ))}
                  </ul>
                </>
              )}
              <p className="rm-grouping__head">What the thread was given</p>
              <ul className="rm-grouping__list">
                {groupingLeftOutLines(last).map((line) => (
                  <li key={line}>{line}</li>
                ))}
              </ul>
              <p className="dim">
                Ran on {last.computer}
                {last.requestedByPerson ? ", asked for by hand." : ", started by itself."} To undo a wrong grouping, take the item out of its epic or edit the
                epic. What a person sets stays as they set it.
              </p>
            </div>
          </details>
        )}
        {error && (
          <p className="dialog-error" role="alert">
            {error}
          </p>
        )}
      </div>
      {offer && (
        <div className="rm-grouping__act">
          <button type="button" className="btn" disabled={busy || blocked != null} aria-describedby={blocked ? whyId : undefined} onClick={() => void start()}>
            {busy ? "Starting…" : "Group now"}
          </button>
          {blocked && (
            <p className="rm-grouping__why dim" id={whyId}>
              {blocked}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

/** One category with its epics: a heading that folds it away, its areas and progress, its summary, and the way to edit or remove it. */
function CategorySection({
  title,
  summary,
  byMachine,
  epics,
  rollup,
  empty,
  onOpen,
  onEdit,
  onRemove,
  whatsLeft,
  qa,
}: {
  title: string;
  summary: string | null;
  /** True for a category the automatic grouping made. */
  byMachine: boolean;
  epics: EpicView[];
  /** What every epic of it adds up to, as the backend counted it. A service older than this sends none. */
  rollup?: Rollup;
  /** What to say where the category has no epic to show. */
  empty: string;
  onOpen(id: string): void;
  onEdit?(): void;
  onRemove?(): void;
  /** "What's left?" on the heading, for a category of the roadmap. */
  whatsLeft?: ReactNode;
  /** "QA" on the heading, for a category of the roadmap. */
  qa?: ReactNode;
}) {
  const [open, setOpen] = useState(true);
  const id = useId();
  return (
    <section className="dl-fold rm-cat" aria-labelledby={`${id}-head`}>
      <div className="rm-cat__bar">
        <h3 className="dl-fold__head rm-cat__head" id={`${id}-head`}>
          <button type="button" className="dl-fold__toggle rm-cat__toggle" aria-expanded={open} aria-controls={id} onClick={() => setOpen((o) => !o)}>
            <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true" className="dl-fold__chevron">
              <path d="M3.5 2 L7 5 L3.5 8" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
            <span className="dl-fold__title">{title}</span>{" "}
            <span className="dl-fold__count">
              {epics.length}
              <span className="sr-only"> {epics.length === 1 ? "epic" : "epics"}</span>
            </span>
          </button>
        </h3>
        {byMachine && (
          <span className="dl-tag dl-esource machine rm-cat__source" title="The automatic grouping made this category. Edit it to give it your own title: what a person sets stays as they set it.">
            Grouped automatically
          </span>
        )}
        {whatsLeft}
        {qa}
        {onEdit && (
          <button type="button" className="btn ghost rm-cat__action" aria-label={`Edit the category ${title}`} onClick={onEdit}>
            Edit
          </button>
        )}
        {onRemove && (
          <button type="button" className="btn ghost rm-cat__action" aria-label={`Remove the category ${title}`} onClick={onRemove}>
            Remove
          </button>
        )}
      </div>
      {rollup && (
        <p className="rm-cat__progress">
          {rollup.areas.length > 0 && <span className="rm-cat__areas">{areasText(rollup.areas)} · </span>}
          {rollupText(rollup)}
        </p>
      )}
      {open && (
        <div id={id} className="dl-fold__body">
          {summary && <p className="rm-cat__summary selectable">{summary}</p>}
          {epics.length === 0 && empty && <p className="rm-cat__none dim">{empty}</p>}
          {epics.map((view) => (
            <EpicRow key={view.epic.id} view={view} onOpen={onOpen} />
          ))}
        </div>
      )}
    </section>
  );
}

/** "Remove the category PQAI?" Its epics stay, in no category. */
function RemoveCategoryDialog({ category, onClose }: { category: Category; onClose(): void }) {
  const removeCategory = useDecisions((s) => s.removeCategory);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const remove = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await removeCategory(category.name);
      onClose();
    } catch (e) {
      setError(toDecisionsError(e).message);
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={`Remove the category ${category.title}?`}
      description="Its epics stay on the roadmap, in no category. Nothing changes on GitHub."
      onClose={onClose}
      size="sm"
    >
      {error && (
        <div className="dialog-body">
          <p className="dialog-error" role="alert">
            {error}
          </p>
        </div>
      )}
      <div className="dialog-actions">
        <button type="button" className="btn" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn danger" disabled={busy} onClick={() => void remove()}>
          {busy ? "Removing…" : "Remove category"}
        </button>
      </div>
    </Dialog>
  );
}
