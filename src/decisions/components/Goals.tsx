// Goals: each category of the roadmap as a goal, and "No category" while it
// has open epics. Read from the team's register, so it is the same in the
// desktop app, on a phone and on the service's web page.
//
// A bar with the area (every area, Mobile, Platform or Core: the choice the
// Roadmap screen remembers too) and how many goals there are. At the top,
// "Decide these first": the open decisions that free the most, as the
// backend orders them. Then one card per goal, in the backend's order: its
// title, its areas and "Yours" when the viewer decides an open decision in
// its way; how complete it is ("2 of 4 epics done · 9 of 14 items done") with
// a meter; "Done", every finished item on one line, oldest first, each with
// its day; "Left", the open items epic by epic, then the open epics with no
// work listed yet; "Open decisions: N", "Open questions: N" and "Open
// expectations: N", each a button that shows those records as their own rows;
// and the goal's epics as compact rows that open the epic.
//
// Which items are done or left, and their order, are the backend's
// `PartDetail`; the figures are its `Rollup`. Nothing here works either out.
// It is read again whenever the roadmap, a decision, a question or an
// expectation changes. Without the team's service it says so in one line.
//
// QA and "What's left?": the bar has "Test everything" in the area it shows;
// a category's card has "What's left?" and "Start QA" in its header
// (`actions`; "No category" has neither, as nothing can be asked of it
// together), and every card one line under its progress, "QA on a local
// network: 9 of 15 epics covered, …" (`extra`); each epic row says what QA
// showed of it. All of it is a chunk of its own (`QaLazy.tsx`,
// `WhatsLeftLazy.tsx`), and what QA has shown is read ONCE for the screen
// (`loadQaCoverage` of everything in its area), never per card: the counts are
// core's (`QaRollup`, `CategoryQa`).

import { memo, useEffect, useId, useState, type ReactNode } from "react";
import { useNow } from "../../lib/useNow";
import { GOALS } from "../nav";
import { ROADMAP_NEEDS_SERVICE, useDecisions } from "../state/store";
import type { EpicItem, EpicView, InTheWay, PartDetail, PartItem, RoadmapArea, RoadmapView, Rollup } from "../types";
import { ROADMAP_AREAS } from "../types";
import { useOpenDecision, useOpenEpic, useOpenExpectation, useOpenQuestion } from "../useNav";
import { ALL_AREAS_LABEL, ROADMAP_AREA_LABEL, areasText, doneText, itemText, itemUrl } from "../lib/roadmapText";
import {
  DECIDE_FIRST_HINT,
  decideFirstErrorText,
  NOTHING_DONE,
  NOTHING_IN_THE_WAY,
  NOTHING_LEFT,
  NO_CATEGORY_GOAL,
  NO_WORK_LISTED,
  YOURS_HINT,
  byEpic,
  completionText,
  decisionsInTheWayText,
  doneItemText,
  goalCountText,
  goalProgress,
  leftStateText,
  meterValueText,
  milestoneText,
  noGoalsText,
  shareText,
  shortDayText,
  shortItemText,
  wayButtonText,
  type WayKind,
} from "../lib/goalText";
import { DecisionRow } from "./DecisionRow";
import { EpicQaLineLazy, GoalQaLineLazy, StartQaOnGoalLazy, TestEverythingButton } from "./QaLazy";
import { WhatsLeftOnCategory } from "./WhatsLeftLazy";
import { ExpectationRow } from "./ExpectationRow";
import { EmptyLine, onRowKeys, Toolbar } from "./ListParts";
import { EpicStatePill } from "./Marks";
import { ExternalLink } from "./PrLine";
import { QuestionRow } from "./QuestionRow";
import "./DecisionRow.css";
import "./Goals.css";

/** One goal as the screen shows it: a category, or the epics in none. */
interface GoalPart {
  key: string;
  /** The category's name; null for the epics in none. */
  category: string | null;
  title: string;
  summary: string | null;
  epics: EpicView[];
  rollup: Rollup;
  detail: PartDetail | undefined;
}

/** The goals of a roadmap read, in the backend's order: every category, then "No category" while it has open epics. */
function goalsOf(view: RoadmapView): GoalPart[] {
  const parts: GoalPart[] = view.categories.map((entry) => ({
    key: `category:${entry.category.name}`,
    category: entry.category.name,
    title: entry.category.title,
    summary: entry.category.summary,
    epics: entry.epics,
    rollup: entry.rollup,
    detail: entry.detail,
  }));
  if (view.uncategorizedRollup.epics.open > 0) {
    parts.push({
      key: "uncategorized",
      category: null,
      title: NO_CATEGORY_GOAL,
      summary: null,
      epics: view.uncategorized,
      rollup: view.uncategorizedRollup,
      detail: view.uncategorizedDetail,
    });
  }
  return parts;
}

export function Goals() {
  const goals = useDecisions((s) => s.goals);
  const area = useDecisions((s) => s.roadmap.area);
  const load = useDecisions((s) => s.loadGoals);
  const loadFirst = useDecisions((s) => s.loadDecideFirst);
  const setArea = useDecisions((s) => s.setRoadmapArea);
  const changes = useDecisions((s) => s.roadmapChanges);
  const loadQa = useDecisions((s) => s.loadQaCoverage);
  const runChanges = useDecisions((s) => s.roadmapRunChanges);
  const areaId = useId();

  // Read when the screen opens, and again whenever something it shows may have changed, or the area does.
  useEffect(() => {
    void load();
  }, [load, changes, area]);
  useEffect(() => {
    void loadFirst();
  }, [loadFirst, changes]);

  const view = goals.view;
  const parts = view ? goalsOf(view) : [];
  const shown = view != null && !goals.unavailable && !goals.error;

  // What QA has shown, read once for the whole screen (every card and epic row reads it from the store), in the area shown.
  useEffect(() => {
    if (shown) void loadQa(area ? { kind: "everything", area } : { kind: "everything" });
  }, [loadQa, shown, area, changes, runChanges]);

  let body: ReactNode;
  if (goals.unavailable) body = <EmptyLine>{ROADMAP_NEEDS_SERVICE}</EmptyLine>;
  else if (goals.error) body = <EmptyLine>{goals.error}</EmptyLine>;
  else if (!view) body = <EmptyLine>Loading goals…</EmptyLine>;
  else
    body = (
      <>
        <DecideFirst />
        {parts.length === 0 ? (
          <EmptyLine>{noGoalsText(area)}</EmptyLine>
        ) : (
          parts.map((part) => (
            <GoalCard
              key={part.key}
              title={part.title}
              summary={part.summary}
              epics={part.epics}
              rollup={part.rollup}
              detail={part.detail}
              actions={
                part.category != null ? (
                  <>
                    <WhatsLeftOnCategory category={part.category} title={part.title} />
                    <StartQaOnGoalLazy category={part.category} title={part.title} area={area} />
                  </>
                ) : undefined
              }
              extra={<GoalQaLineLazy category={part.category} area={area} />}
              epicActions={epicQaLine}
            />
          ))
        )}
      </>
    );

  return (
    <section className="dl-screen" aria-label="Goals" onKeyDown={onRowKeys}>
      <Toolbar actions={shown ? <TestEverythingButton area={area} /> : undefined}>
        <label className="sr-only" htmlFor={areaId}>
          Area
        </label>
        <select
          id={areaId}
          className="input gl-area"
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
        {shown && <span className="dim">{goalCountText(parts.length)}</span>}
      </Toolbar>
      {body}
    </section>
  );
}

/** An epic row's QA line, from the screen's one read. */
function epicQaLine(view: EpicView): ReactNode {
  return <EpicQaLineLazy epic={view.epic.id} load={false} />;
}

/** "Decide these first": the open decisions that free the most, as the backend ordered them. Nothing when there are none. */
function DecideFirst() {
  const first = useDecisions((s) => s.decideFirst);
  const openDecision = useOpenDecision();
  const now = useNow();
  const titleId = useId();
  if (first.items.length === 0 && !first.error) return null;
  return (
    <section className="gl-first" aria-labelledby={titleId}>
      <h3 className="gl-first__title" id={titleId}>
        Decide these first
      </h3>
      <p className="gl-first__hint dim">{DECIDE_FIRST_HINT}</p>
      {first.error && <EmptyLine>{decideFirstErrorText(first.error)}</EmptyLine>}
      <div className="gl-first__rows">
        {first.items.map((view) => (
          <DecisionRow key={view.decision.id} view={view} now={now} onOpen={(id) => openDecision(id, GOALS)} />
        ))}
      </div>
    </section>
  );
}

/** Opens what an item is: an issue or a pull request on GitHub (a link), anything else on its page here. */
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

export interface GoalCardProps {
  title: string;
  summary: string | null;
  /** Every epic of the goal, as the backend ordered them. */
  epics: EpicView[];
  rollup: Rollup;
  /** What it has done and has left. Absent from a service older than it. */
  detail: PartDetail | undefined;
  /** Buttons at the end of the card's header ("What's left?", "Start QA"). */
  actions?: ReactNode;
  /** One more line under the progress ("QA on a local network: …"). */
  extra?: ReactNode;
  /** What goes beside each epic row (its QA line). */
  epicActions?: (view: EpicView) => ReactNode;
}

/** One goal: its title, areas and progress, what is done, what is left, what is in its way, and its epics. */
export function GoalCard({ title, summary, epics, rollup, detail, actions, extra, epicActions }: GoalCardProps) {
  const titleId = useId();
  const openEpic = useOpenEpic();
  const progress = goalProgress(rollup);
  const share = shareText(progress);
  const go = (id: string) => openEpic(id, GOALS);
  return (
    <section className="gl-goal" aria-labelledby={titleId}>
      <header className="gl-goal__head">
        <div className="gl-goal__name">
          <h3 className="gl-goal__title" id={titleId}>
            {title}
          </h3>
          {detail?.yours && (
            <span className="dl-tag gl-goal__yours" title={YOURS_HINT}>
              Yours
            </span>
          )}
        </div>
        {actions && <div className="gl-goal__actions">{actions}</div>}
      </header>
      <p className="gl-goal__areas">{rollup.areas.length > 0 ? areasText(rollup.areas) : "No area yet"}</p>
      {summary && <p className="gl-goal__summary selectable">{summary}</p>}
      <div className="gl-progress">
        {progress.share != null && (
          <div
            className="meter gl-progress__meter"
            role="meter"
            aria-label={`How complete ${title} is`}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(progress.share * 100)}
            aria-valuetext={meterValueText(progress) ?? undefined}
          >
            <div className="fill" style={{ width: `${Math.round(progress.share * 100)}%` }} />
          </div>
        )}
        {share && <span className="gl-progress__share">{share}</span>}
        <span className="gl-progress__text">{completionText(progress)}</span>
      </div>
      {extra}
      {detail && (
        <>
          <DoneLine done={detail.done} />
          <LeftList left={detail.left} empty={detail.emptyEpics} epics={epics} onOpenEpic={go} />
        </>
      )}
      <WayButtons way={rollup.inTheWay} />
      <EpicList epics={epics} onOpen={go} actions={epicActions} />
    </section>
  );
}

/** An item's reference, opening it: an issue or a pull request on GitHub, anything else on its page here. */
function ItemRef({ item, className, label, children }: { item: EpicItem; className: string; label?: string; children: ReactNode }) {
  const openItem = useOpenItem();
  const url = itemUrl(item);
  if (url) {
    return (
      <ExternalLink href={url} className={className}>
        {label && <span className="sr-only">{label}</span>}
        <span aria-hidden={label ? true : undefined}>{children}</span>
      </ExternalLink>
    );
  }
  return (
    <button type="button" className={className} aria-label={label} onClick={() => openItem(item)}>
      {children}
    </button>
  );
}

/** Every finished item on one line, oldest first, each with its day. */
function DoneLine({ done }: { done: PartItem[] }) {
  const titleId = useId();
  const now = useNow();
  return (
    <div className="gl-part" role="group" aria-labelledby={titleId}>
      <h4 className="gl-part__title" id={titleId}>
        Done <span className="dl-fold__count">{done.length}</span>
      </h4>
      {done.length === 0 ? (
        <p className="gl-none dim">{NOTHING_DONE}</p>
      ) : (
        <ol className="gl-done">
          {done.map((entry) => {
            const day = shortDayText(entry.at, now);
            const full = doneItemText(entry, now);
            return (
              <li key={`${entry.epic}:${itemText(entry.item)}`} className="gl-done__item" title={full}>
                <ItemRef item={entry.item} className="gl-chip" label={full}>
                  <span className="gl-chip__body">
                    <span className="mono gl-chip__ref">{shortItemText(entry.item)}</span>
                    {entry.title && <span className="gl-chip__title">{entry.title}</span>}
                    {day && <span className="gl-chip__day">{day}</span>}
                  </span>
                </ItemRef>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}

/** The open items epic by epic, then the open epics with nothing in them yet. */
function LeftList({ left, empty, epics, onOpenEpic }: { left: PartItem[]; empty: string[]; epics: EpicView[]; onOpenEpic(id: string): void }) {
  const titleId = useId();
  const titleOf = (id: string) => epics.find((view) => view.epic.id === id)?.epic.title ?? id;
  const groups = byEpic(left);
  return (
    <div className="gl-part" role="group" aria-labelledby={titleId}>
      <h4 className="gl-part__title" id={titleId}>
        Left <span className="dl-fold__count">{left.length}</span>
      </h4>
      {groups.length === 0 && empty.length === 0 && <p className="gl-none dim">{NOTHING_LEFT}</p>}
      {groups.map((group, index) => (
        <div key={`${group.epic}:${index}`} className="gl-left">
          <button type="button" className="dl-textlink gl-left__epic" onClick={() => onOpenEpic(group.epic)}>
            {titleOf(group.epic)}
          </button>
          <ul className="gl-left__items">
            {group.items.map((entry) => (
              <li key={itemText(entry.item)} className="gl-left__item">
                <ItemRef item={entry.item} className="dl-textlink mono gl-left__ref">
                  {shortItemText(entry.item)}
                </ItemRef>{" "}
                {entry.title && <span className="gl-left__title selectable">{entry.title}</span>}{" "}
                <span className={`gl-left__state ${entry.state}`}>{leftStateText(entry)}</span>
              </li>
            ))}
          </ul>
        </div>
      ))}
      {empty.length > 0 && (
        <div className="gl-left">
          <p className="gl-left__empty">{NO_WORK_LISTED}</p>
          <ul className="gl-left__items">
            {empty.map((id) => (
              <li key={id} className="gl-left__item">
                <button type="button" className="dl-textlink" onClick={() => onOpenEpic(id)}>
                  {titleOf(id)}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

const WAY_KINDS: readonly WayKind[] = ["decisions", "questions", "expectations"];

/** "Open decisions: 2" and the rest, each a button that shows those records as their own rows, and hides them again. */
function WayButtons({ way }: { way: InTheWay }) {
  const [open, setOpen] = useState<WayKind | null>(null);
  const listId = useId();
  const buttonId = useId();
  const total = way.decisions.length + way.questions.length + way.expectations.length;
  const openCount = open ? way[open].length : 0;
  // A list whose count went down to none closes, so it never comes back open by itself.
  useEffect(() => {
    if (open && openCount === 0) setOpen(null);
  }, [open, openCount]);
  if (total === 0) return <p className="gl-none dim">{NOTHING_IN_THE_WAY}</p>;
  return (
    <div className="gl-part">
      <div className="gl-way" role="group" aria-label="In its way">
        {WAY_KINDS.map((kind) => {
          const count = way[kind].length;
          if (count === 0) {
            return (
              <span key={kind} className="gl-way__none">
                {wayButtonText(kind, 0)}
              </span>
            );
          }
          return (
            <button
              key={kind}
              id={`${buttonId}-${kind}`}
              type="button"
              className="btn gl-way__button"
              aria-expanded={open === kind}
              aria-controls={open === kind ? listId : undefined}
              onClick={() => setOpen((shown) => (shown === kind ? null : kind))}
            >
              {wayButtonText(kind, count)}
            </button>
          );
        })}
      </div>
      {open && openCount > 0 && <WayRows id={listId} labelledBy={`${buttonId}-${open}`} kind={open} ids={way[open]} />}
    </div>
  );
}

/** A record that is still being read: its id, which already opens it. */
function PlainRow({ id, onOpen }: { id: string; onOpen(id: string): void }) {
  return (
    <button type="button" className="dl-row" data-dl-row={id} onClick={() => onOpen(id)}>
      <span className="dl-row__main">
        <span className="dl-row__title">
          <span className="mono">{id}</span>
        </span>
      </span>
    </button>
  );
}

/** The records of one kind in a goal's way, as their own lists draw them. Those not held yet are read. */
function WayRows({ id, labelledBy, kind, ids }: { id: string; labelledBy: string; kind: WayKind; ids: string[] }) {
  const views = useDecisions((s) => s.views);
  const open = useDecisions((s) => s.open);
  const questions = useDecisions((s) => s.questions);
  const expectations = useDecisions((s) => s.expectations);
  const me = useDecisions((s) => s.me?.login ?? null);
  const load = useDecisions((s) => s.load);
  const loadQuestion = useDecisions((s) => s.loadQuestion);
  const loadExpectation = useDecisions((s) => s.loadExpectation);
  const openDecision = useOpenDecision();
  const openQuestion = useOpenQuestion();
  const openExpectation = useOpenExpectation();
  const now = useNow();
  const decisionOf = (wanted: string) => views[wanted] ?? open.find((view) => view.decision.id === wanted);
  const held = (wanted: string) =>
    kind === "decisions" ? decisionOf(wanted) != null : kind === "questions" ? questions[wanted] != null : expectations[wanted] != null;
  const missing = ids.filter((wanted) => !held(wanted)).join(",");

  useEffect(() => {
    for (const wanted of missing.split(",").filter(Boolean)) {
      if (kind === "decisions") void load(wanted);
      else if (kind === "questions") void loadQuestion(wanted);
      else void loadExpectation(wanted);
    }
  }, [kind, missing, load, loadQuestion, loadExpectation]);

  const goDecision = (wanted: string) => openDecision(wanted, GOALS);
  const goQuestion = (wanted: string) => openQuestion(wanted, GOALS);
  const goExpectation = (wanted: string) => openExpectation(wanted, GOALS);
  return (
    <div id={id} className="gl-way__rows" role="region" aria-labelledby={labelledBy}>
      {ids.map((wanted) => {
        if (kind === "decisions") {
          const view = decisionOf(wanted);
          return view ? <DecisionRow key={wanted} view={view} now={now} onOpen={goDecision} /> : <PlainRow key={wanted} id={wanted} onOpen={goDecision} />;
        }
        if (kind === "questions") {
          const view = questions[wanted];
          return view ? <QuestionRow key={wanted} view={view} me={me} onOpen={goQuestion} /> : <PlainRow key={wanted} id={wanted} onOpen={goQuestion} />;
        }
        const view = expectations[wanted];
        return view ? (
          <ExpectationRow key={wanted} view={view} me={me} onOpen={goExpectation} />
        ) : (
          <PlainRow key={wanted} id={wanted} onOpen={goExpectation} />
        );
      })}
    </div>
  );
}

/** The goal's epics as compact rows. */
function EpicList({ epics, onOpen, actions }: { epics: EpicView[]; onOpen(id: string): void; actions?: (view: EpicView) => ReactNode }) {
  const titleId = useId();
  return (
    <div className="gl-part" role="group" aria-labelledby={titleId}>
      <h4 className="gl-part__title" id={titleId}>
        Epics <span className="dl-fold__count">{epics.length}</span>
      </h4>
      {epics.length === 0 ? (
        <p className="gl-none dim">No epic yet.</p>
      ) : (
        <div className="gl-epics">
          {epics.map((view) => (
            <GoalEpicRow key={view.epic.id} view={view} onOpen={onOpen} actions={actions?.(view)} />
          ))}
        </div>
      )}
    </div>
  );
}

export interface GoalEpicRowProps {
  view: EpicView;
  onOpen(id: string): void;
  /** Buttons beside the row, outside the part that opens the epic ("What's left?", "Start QA"). */
  actions?: ReactNode;
}

/** One epic of a goal: where it stands and its title, then its areas, how much is done, its milestone and the decisions in its way. A press opens it. */
function GoalEpicRowImpl({ view, onOpen, actions }: GoalEpicRowProps) {
  const epic = view.epic;
  const areas = view.areas?.length ? areasText(view.areas) : null;
  const done = view.progress ? (doneText(view.progress.all) ?? NO_WORK_LISTED.toLowerCase()) : null;
  const milestone = epic.observed?.milestone ?? null;
  const way = decisionsInTheWayText(view.inTheWay.decisions.length);
  return (
    <div className="gl-epic">
      <button type="button" className="dl-row gl-epic__open" data-dl-row={epic.id} onClick={() => onOpen(epic.id)}>
        <span className="dl-row__main">
          {/* The spaces between parts keep the row's accessible name readable; flex layout ignores them. */}
          <span className="dl-row__title">
            <EpicStatePill state={epic.state.state} /> <span className="dl-row__question">{epic.title}</span>{" "}
            {milestone && <span className="dl-tag gl-epic__milestone">{milestoneText(milestone)}</span>}
          </span>{" "}
          <span className="dl-row__sub">
            {[areas, done].filter(Boolean).join(" · ")}
            {way && <span className="gl-epic__way"> · {way}</span>}
          </span>
        </span>
      </button>
      {actions && <span className="gl-epic__actions">{actions}</span>}
    </div>
  );
}

export const GoalEpicRow = memo(GoalEpicRowImpl);
