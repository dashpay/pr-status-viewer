// Words for Goals: the roadmap by version, each version's epics with how far
// each has got, and an epic's tasks. Pure. Nothing here decides which version
// an epic is in, how far it has got, or the order of anything: the versions,
// their epics and each share are the backend's (`ReleaseView`,
// `EpicView.percent`), and so are an epic's tasks and their order
// (`EpicView.tasks`).

import type { EpicItem, EpicView, PartItem, ReleaseView, RoadmapArea } from "../types";
import { ITEM_STATE_LABEL, ROADMAP_AREA_LABEL, itemSentence } from "./roadmapText";
import { countText } from "./text";

/** The heading of the epics with no version, set or guessed. */
export const NO_VERSION = "No version yet";

/** The category drop-down's first choice. */
export const ALL_CATEGORIES_LABEL = "All categories";

/** Said for an open epic with nothing in it that counts. */
export const NO_WORK_LISTED = "No work listed yet";

/** Where an epic's tasks go while they are read. */
export const LOADING_TASKS = "Loading its tasks…";

/** Where an epic's tasks go when the team's service is older than them. */
export const TASKS_NOT_SENT = "The team's service does not list tasks yet. Open the epic to see what belongs to it.";

/** What the screen says when the team's service is older than versions. */
export const VERSIONS_NOT_SENT = "The team's service is older than this app and does not lay the roadmap out by version yet.";

/** Under the version field of an epic's forms. */
export const VERSION_HINT = "The release it is planned for, named with its project: Platform v5.2.0, Core v24.";

/** Said beside a version that was guessed, because none was set. */
export const VERSION_GUESSED = "from the milestone of its GitHub issue";

/** "3 versions". */
export function versionCountText(count: number): string {
  return countText(count, "version", "versions");
}

/** What the screen says when it has no version to show. */
export function noVersionsText(area: RoadmapArea | null, category: string | null): string {
  if (area && category) return `No epic of ${category} is in ${ROADMAP_AREA_LABEL[area]}.`;
  if (area) return `No epic is in ${ROADMAP_AREA_LABEL[area]}.`;
  if (category) return `${category} has no epic yet.`;
  return "The roadmap has no epic yet.";
}

/** A version's heading: its name, or "No version yet". */
export function versionTitle(release: Pick<ReleaseView, "release">): string {
  return release.release ?? NO_VERSION;
}

/** "62% done", or null when the backend gave no share. */
export function percentText(percent: number | null | undefined): string | null {
  return percent == null ? null : `${percent}% done`;
}

/** A version's epics in words: "2 of 13 epics done", from the backend's count of every epic of it. */
export function versionEpicsText(release: Pick<ReleaseView, "rollup">): string {
  const epics = release.rollup.epics;
  return `${epics.done} of ${countText(epics.done + epics.open + epics.dropped, "epic", "epics")} done`;
}

/** How many of an epic's items are still to do: the open ones and those not read yet. */
export function leftCount(view: Pick<EpicView, "progress">): number {
  return view.progress.all.open + view.progress.all.unseen;
}

/** "3 left", or null when nothing is. */
export function leftText(view: Pick<EpicView, "progress">): string | null {
  const left = leftCount(view);
  return left > 0 ? `${left} left` : null;
}

/**
 * How far an epic has got, in words beside its meter: "62% done · 3 left",
 * "100% done", "No work listed yet" for an open one with nothing that
 * counts, and null for a dropped one, whose state says it all.
 */
export function epicProgressText(view: Pick<EpicView, "epic" | "progress" | "percent">): string | null {
  const share = percentText(view.percent);
  if (share == null) return view.epic.state.state === "open" ? NO_WORK_LISTED : null;
  // A person's word that it is done comes first: what is still open in it is not said to be left.
  const left = view.epic.state.state === "open" ? leftText(view) : null;
  return left ? `${share} · ${left}` : share;
}

/** An epic's version as its page says it: "Platform v5.2.0", with where a guessed one came from. null for none. */
export function epicVersionText(view: Pick<EpicView, "release" | "releaseGuessed">): string | null {
  if (!view.release) return null;
  return view.releaseGuessed ? `${view.release} (${VERSION_GUESSED})` : view.release;
}

/** An item as a task says it: `platform#6101` for an issue or a pull request, the id of anything else. */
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

/** A day as a task says it: "17 Dec", with the year when it is not this year's. null for no day. */
export function shortDayText(iso: string | null, now: number): string | null {
  if (!iso) return null;
  const t = Date.parse(iso);
  if (!Number.isFinite(t)) return null;
  const day = new Date(t);
  const sameYear = day.getFullYear() === new Date(now).getFullYear();
  return day.toLocaleDateString(undefined, sameYear ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" });
}

/** Where a task stands: "Open", "Not read yet", "Dropped", or "Done 17 Dec" when its day is known. */
export function taskStateText(task: Pick<PartItem, "state" | "at">, now: number): string {
  const day = task.state === "done" ? shortDayText(task.at, now) : null;
  return day ? `${ITEM_STATE_LABEL[task.state]} ${day}` : ITEM_STATE_LABEL[task.state];
}

/** A task in full, for a screen reader: "pull request dashpay/platform#6101, Hybrid signer". */
export function taskLabel(task: Pick<PartItem, "item" | "title">): string {
  return [itemSentence(task.item), task.title].filter(Boolean).join(", ");
}

/** The three parts an epic's tasks are shown in, in the backend's order. */
export type TaskPart = "left" | "done" | "dropped";

export const TASK_PART_LABEL: Record<TaskPart, string> = { left: "Left", done: "Done", dropped: "Dropped" };

const partOf = (task: Pick<PartItem, "state">): TaskPart => (task.state === "done" ? "done" : task.state === "dropped" ? "dropped" : "left");

/** An epic's tasks in their parts, each run of the backend's list kept in its order. */
export function taskParts(tasks: readonly PartItem[]): { part: TaskPart; tasks: PartItem[] }[] {
  const parts: { part: TaskPart; tasks: PartItem[] }[] = [];
  for (const task of tasks) {
    const part = partOf(task);
    const last = parts[parts.length - 1];
    if (last && last.part === part) last.tasks.push(task);
    else parts.push({ part, tasks: [task] });
  }
  return parts;
}
