// Words for Goals: each roadmap category as a goal, with how complete it is,
// what is done, what is left and what is in its way. Pure. Nothing here
// decides which items are done or left, or in what order: that is the
// backend's `PartDetail`. The figures are the backend's `Rollup`, said in
// words; the one rule applied here is the screen's own, that an open epic
// with nothing in it yet counts in neither figure.

import type { EpicItem, PartItem, RoadmapArea, Rollup } from "../types";
import { ITEM_STATE_LABEL, ROADMAP_AREA_LABEL, itemSentence } from "./roadmapText";
import { countText } from "./text";

/** The goal made of the epics in no category. */
export const NO_CATEGORY_GOAL = "No category";

/** Under "Decide these first". */
export const DECIDE_FIRST_HINT = "The open decisions that free the most.";

/** Under "Decide these first" when they could not be read: "They could not be read: <why>". */
export function decideFirstErrorText(error: string): string {
  return `They could not be read: ${error}`;
}

/** Said for an epic, or a whole goal, that has nothing in it yet. */
export const NO_WORK_LISTED = "No work listed yet";

/** Beside "Yours": why the goal is the viewer's. */
export const YOURS_HINT = "You decide one of the open decisions in its way.";

/** Where a goal has nothing done yet. */
export const NOTHING_DONE = "Nothing is done yet.";

/** Where a goal has nothing left. */
export const NOTHING_LEFT = "Nothing is left.";

/** Where nothing is in a goal's way. */
export const NOTHING_IN_THE_WAY = "Nothing is in its way.";

/** "3 goals". */
export function goalCountText(count: number): string {
  return countText(count, "goal", "goals");
}

/** What the screen says when it has no goal to show. */
export function noGoalsText(area: RoadmapArea | null): string {
  return area ? `No goal has an epic in ${ROADMAP_AREA_LABEL[area]}.` : "The roadmap has no category yet.";
}

/** How complete a goal is, from what the backend counted: its epics and its items done, out of those that count. */
export interface GoalProgress {
  epicsDone: number;
  /** Every epic of the goal, done, open or dropped: the Roadmap heading's total. */
  epics: number;
  itemsDone: number;
  items: number;
  /** Open epics with nothing in them yet, named in a clause of their own. */
  emptyEpics: number;
  /** The share done, 0 to 1: of the items when there are any, else of the epics. null when nothing counts. */
  share: number | null;
}

export function goalProgress(rollup: Rollup): GoalProgress {
  // The same totals as the Roadmap heading (`rollupText`), so the two screens never disagree.
  const epics = rollup.epics.done + rollup.epics.open + rollup.epics.dropped;
  const items = rollup.items.done + rollup.items.open + rollup.items.dropped + rollup.items.unseen;
  const share = items > 0 ? rollup.items.done / items : epics > 0 ? rollup.epics.done / epics : null;
  return { epicsDone: rollup.epics.done, epics, itemsDone: rollup.items.done, items, emptyEpics: rollup.emptyOpenEpics, share };
}

/** "2 of 4 epics done · 9 of 14 items done · 1 epic with no work listed yet", or "No work listed yet". */
export function completionText(progress: GoalProgress): string {
  const parts: string[] = [];
  if (progress.epics > 0) parts.push(`${progress.epicsDone} of ${countText(progress.epics, "epic", "epics")} done`);
  if (progress.items > 0) parts.push(`${progress.itemsDone} of ${countText(progress.items, "item", "items")} done`);
  if (progress.emptyEpics > 0) {
    const empty = `${countText(progress.emptyEpics, "epic", "epics")} with no work listed yet`;
    parts.push(parts.length ? empty : empty.charAt(0).toUpperCase() + empty.slice(1));
  }
  return parts.length ? parts.join(" · ") : NO_WORK_LISTED;
}

/** The meter's text label, saying what it measures: "64% of items done", "25% of epics done", or null when nothing counts. */
export function shareText(progress: GoalProgress): string | null {
  if (progress.share == null) return null;
  return `${Math.round(progress.share * 100)}% of ${progress.items > 0 ? "items" : "epics"} done`;
}

/** What the meter measures, for a screen reader: "9 of 14 items done", or "2 of 4 epics done". */
export function meterValueText(progress: GoalProgress): string | null {
  if (progress.items > 0) return `${progress.itemsDone} of ${countText(progress.items, "item", "items")} done`;
  if (progress.epics > 0) return `${progress.epicsDone} of ${countText(progress.epics, "epic", "epics")} done`;
  return null;
}

/** The three kinds of record that can be in a goal's way. */
export type WayKind = "decisions" | "questions" | "expectations";

const WAY_LABEL: Record<WayKind, string> = {
  decisions: "Open decisions",
  questions: "Open questions",
  expectations: "Open expectations",
};

/** "Open questions: 7". */
export function wayButtonText(kind: WayKind, count: number): string {
  return `${WAY_LABEL[kind]}: ${count}`;
}

/** An item as a chip says it: `platform#6101` for an issue or a pull request, the id of anything else. */
export function shortItemText(item: EpicItem): string {
  switch (item.kind) {
    case "issue":
    case "pullRequest":
      return `${item.repo.slice(item.repo.indexOf("/") + 1)}#${item.number}`;
    case "decision":
      return item.decision;
    case "question":
      return item.question;
    case "expectation":
      return item.expectation;
  }
}

/** A day as a chip says it: "17 Dec", with the year when it is not this year's. null for no day. */
export function shortDayText(iso: string | null, now: number): string | null {
  if (!iso) return null;
  const t = Date.parse(iso);
  if (!Number.isFinite(t)) return null;
  const day = new Date(t);
  const sameYear = day.getFullYear() === new Date(now).getFullYear();
  return day.toLocaleDateString(undefined, sameYear ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" });
}

/** A done item in full, for a screen reader and a tooltip: "pull request dashpay/platform#6101, Hybrid signer, done 17 Dec". */
export function doneItemText(entry: PartItem, now: number): string {
  const day = shortDayText(entry.at, now);
  return [itemSentence(entry.item), entry.title, day ? `done ${day}` : "done"].filter(Boolean).join(", ");
}

/** Where an item that is left stands: "Open", or "Not read yet". */
export function leftStateText(entry: PartItem): string {
  return ITEM_STATE_LABEL[entry.state];
}

/** "Milestone v5.2". */
export function milestoneText(milestone: string): string {
  return `Milestone ${milestone}`;
}

/** "2 decisions in its way", or null when none is. */
export function decisionsInTheWayText(count: number): string | null {
  return count > 0 ? `${countText(count, "decision", "decisions")} in its way` : null;
}

/** The left items of a goal, grouped by the epic they belong to, in the order the backend sent them. */
export function byEpic(entries: readonly PartItem[]): { epic: string; items: PartItem[] }[] {
  const groups: { epic: string; items: PartItem[] }[] = [];
  for (const entry of entries) {
    const last = groups[groups.length - 1];
    if (last && last.epic === entry.epic) last.items.push(entry);
    else groups.push({ epic: entry.epic, items: [entry] });
  }
  return groups;
}
