// The mock backend's copy of core's rules for the roadmap
// (`crates/decisions-core/src/roadmap/`): how an epic and a category are made
// (`mod.rs`), the areas and the one table that guesses an epic's area
// (`area.rs`), every way an epic changes and what the import and the automatic
// grouping may not change (`change.rs`), what is in an epic's way (`way.rs`),
// where each item stands and what a category adds up to (`progress.rs`), what
// a category has done and has left, item by item (`detail.rs`), and the views
// worked out for a caller (`api/roadmap.rs`). Only the mock uses
// this; the UI shows what the backend's views say and never works a rule out
// itself. Every refusal carries core's code and core's sentence.
//
// The current time is always a parameter, as in core.

import { DecisionsError } from "../api";
import type {
  Category,
  CategoryName,
  CategoryView,
  Decision,
  Epic,
  EpicChange,
  EpicField,
  EpicFilter,
  EpicId,
  EpicItem,
  EpicItemReport,
  EpicItemState,
  EpicJoin,
  EpicObserved,
  EpicProgress,
  EpicSkipped,
  EpicView,
  Expectation,
  GithubState,
  InTheWay,
  IssueRef,
  ItemState,
  NewEpic,
  Problem,
  Question,
  GroupingRun,
  LastGrouping,
  Login,
  PartDetail,
  PartItem,
  ReleaseView,
  RoadmapArea,
  RoadmapSource,
  RoadmapView,
  Rollup,
  Sighting,
  Tally,
} from "../types";
import { ROADMAP_AREAS } from "../types";
import { isOpenStatus } from "./engine";
import { cleanText } from "./groupingEngine";
import { dayOf, invalid, isOpen as isOpenExpectation, Tree } from "./expectationEngine";
import { isOpenQuestion } from "./questionEngine";

// Core's `limits.rs`.
export const MAX_EPIC_TITLE_CHARS = 120;
export const MAX_EPIC_SUMMARY_CHARS = 2000;
export const MAX_EPIC_RELEASE_CHARS = 60;
export const MAX_EPIC_ITEMS = 500;
export const MAX_EPIC_LEFT_OUT = 500;
export const MAX_CATEGORY_TITLE_CHARS = 100;
export const MAX_CATEGORY_SUMMARY_CHARS = 1000;
export const MAX_EPIC_ISSUE_REPORTS = 500;
export const MAX_OBSERVED_TEXT_CHARS = 300;
export const MAX_URL_CHARS = 2000;
export const MAX_EPIC_ITEM_REPORTS = 200;

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const iso = (now: number) => new Date(now).toISOString();
const chars = (text: string) => [...text].length;

/** Core's `sentence`: a capital first letter and a full stop. */
function sentence(text: string): string {
  const s = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.?!]$/.test(s) ? s : `${s}.`;
}

/** Core's `CategoryName` rule, which is a team name's: 1 to 39 lower-case letters, digits or hyphens. */
export function isCategoryName(text: string): boolean {
  return /^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$/.test(text);
}

/** The number in `R-<number>`. */
export function epicNumber(id: EpicId): number {
  return Number(id.slice(2)) || 1;
}

/** Core's `Source::is_person`. */
export function isPerson(by: RoadmapSource): boolean {
  return by.kind === "person";
}

/** Core's `Item::describe`. */
export function describeItem(item: EpicItem): string {
  switch (item.kind) {
    case "issue":
      return `issue ${item.repo}#${item.number}`;
    case "pullRequest":
      return `pull request ${item.repo}#${item.number}`;
    case "decision":
      return `decision ${item.decision}`;
    case "question":
      return `question ${item.question}`;
    case "expectation":
      return `expectation ${item.expectation}`;
  }
}

/** Core's equality of two items: the same kind and the same thing, repository names without regard to case. */
export function sameItem(a: EpicItem, b: EpicItem): boolean {
  if (a.kind !== b.kind) return false;
  switch (a.kind) {
    case "issue":
    case "pullRequest":
      return same(a.repo, (b as typeof a).repo) && a.number === (b as typeof a).number;
    case "decision":
      return a.decision === (b as typeof a).decision;
    case "question":
      return a.question === (b as typeof a).question;
    case "expectation":
      return a.expectation === (b as typeof a).expectation;
  }
}

const sameIssue = (a: IssueRef, b: IssueRef) => same(a.repo, b.repo) && a.number === b.number;
const issueText = (issue: IssueRef) => `${issue.repo}#${issue.number}`;

/** Core's `Item::in_one_epic_only`: an issue or a pull request. */
export function inOneEpicOnly(item: EpicItem): boolean {
  return item.kind === "issue" || item.kind === "pullRequest";
}

/** Core's `Epic::is_open`. */
export function isOpenEpic(epic: Pick<Epic, "state">): boolean {
  return epic.state.state === "open";
}

/** Core's `Epic::has`. */
export function hasItem(epic: Epic, item: EpicItem): boolean {
  return epic.items.some((join) => sameItem(join.item, item));
}

// Core's `area.rs`: the one table that guesses an epic's area.
const CORE_REPOSITORIES = ["dashpay/dash", "dashpay/rust-dashcore"];
const MOBILE_REPOSITORIES = ["dashpay/dashwallet-ios", "dashpay/dash-wallet", "dashpay/dashj"];

/** Core's `Area::of_project`: Core for dashpay/dash and rust-dashcore, Mobile for the three wallet repositories, Platform for every other and for none. */
export function areaOfProject(project: string | null): RoadmapArea {
  if (project == null) return "platform";
  if (CORE_REPOSITORIES.some((known) => same(known, project))) return "core";
  if (MOBILE_REPOSITORIES.some((known) => same(known, project))) return "mobile";
  return "platform";
}

/** Core's `area_set`: each area once, in the order of `ROADMAP_AREAS`. */
export function areaSet(areas: readonly RoadmapArea[]): RoadmapArea[] {
  return ROADMAP_AREAS.filter((area) => areas.includes(area));
}

// Core's `release.rs`: the version an epic is planned for.
const PROJECT_LABELS: [string, string][] = [
  ["dashpay/platform", "Platform"],
  ["dashpay/dash", "Core"],
  ["dashpay/dash-evo-tool", "Dash Evo Tool"],
  ["dashpay/grovedb", "GroveDB"],
];

/** Core's `release::label`: what people call a project in a version's name; a repository not in the table by its own name. */
export function releaseLabel(repo: string): string {
  return PROJECT_LABELS.find(([known]) => same(known, repo))?.[1] ?? repo.slice(repo.lastIndexOf("/") + 1);
}

/** Core's `release::clean`: one space between its words and none at either end; null for nothing but spaces. */
export function cleanRelease(text: string): string | null {
  const words = text.split(/\s+/u).filter(Boolean);
  return words.length ? words.join(" ") : null;
}

/** Core's `release::guess`: the project's name and the milestone, or the milestone alone when it names its project already. */
export function guessRelease(repo: string, milestone: string): string | null {
  const cleaned = cleanRelease(milestone);
  if (cleaned == null) return null;
  const project = releaseLabel(repo);
  return same(cleaned.slice(0, project.length), project) ? cleaned : `${project} ${cleaned}`;
}

/** The runs of a version's name as core's `release::order` compares them: digits as a number, anything else without regard to case. */
function releaseRuns(text: string): (bigint | string)[] {
  return (text.match(/[0-9]+|[^0-9]+/gu) ?? []).map((run) => (/^[0-9]/u.test(run) ? BigInt(run) : run.toLowerCase()));
}

/** Core's `release::order`: words without regard to case, numbers as numbers, then the text itself. */
export function releaseOrder(a: string, b: string): number {
  const left = releaseRuns(a);
  const right = releaseRuns(b);
  for (let index = 0; index < Math.min(left.length, right.length); index += 1) {
    const x = left[index];
    const y = right[index];
    // A number sorts before text, as in core's `Run`.
    if (typeof x !== typeof y) return typeof x === "bigint" ? -1 : 1;
    if (x !== y) return x < y ? -1 : 1;
  }
  return left.length - right.length || (a < b ? -1 : a > b ? 1 : 0);
}

/** Core's `Epic::effective_release`: the version set, or the one guessed from the milestone of its GitHub issue. */
export function effectiveRelease(epic: Epic): { release: string | null; guessed: boolean } {
  if (epic.release != null) return { release: epic.release, guessed: false };
  const milestone = epic.anchor ? epic.observed?.milestone : null;
  const guessed = epic.anchor && milestone != null ? guessRelease(epic.anchor.repo, milestone) : null;
  return { release: guessed, guessed: guessed != null };
}

/** Core's `Epic::effective_areas`: the areas set, or the one guessed from its project. */
export function effectiveAreas(epic: Epic): { areas: RoadmapArea[]; guessed: boolean } {
  const stored = epic.areas ?? [];
  return stored.length === 0 ? { areas: [areaOfProject(epic.project)], guessed: true } : { areas: areaSet(stored), guessed: false };
}

/** Core's `GithubState::progress`. */
export function githubProgress(state: GithubState): "open" | "done" | "dropped" {
  if (state === "open") return "open";
  return state === "completed" || state === "merged" ? "done" : "dropped";
}

/** Core's `GithubState::fits`. */
export function githubStateFits(state: GithubState, item: EpicItem): boolean {
  if (item.kind === "issue") return state === "open" || state === "completed" || state === "notPlanned" || state === "duplicate";
  if (item.kind === "pullRequest") return state === "open" || state === "merged" || state === "closed";
  return false;
}

/** Core's `Sighting::problems`. */
export function sightingProblems(seen: Sighting, field: string, item: EpicItem): Problem[] {
  const problems: Problem[] = [];
  if (!seen.title.trim()) problems.push({ field: `${field}.title`, message: "The title is empty." });
  else tooLong(problems, `${field}.title`, "The title", seen.title, MAX_OBSERVED_TEXT_CHARS);
  if (!githubStateFits(seen.state, item)) {
    problems.push({ field: `${field}.state`, message: `The ${describeItem(item)} cannot be in that state on GitHub.` });
  }
  if (seen.state === "open" && seen.closedAt != null) {
    problems.push({ field: `${field}.closedAt`, message: "Something open on GitHub has no time it was closed." });
  }
  return problems;
}

/** Core's `Sighting::same_sight`. */
function sameItemSight(a: Sighting, b: Sighting): boolean {
  return a.title === b.title && a.state === b.state && a.closedAt === b.closedAt;
}

function tooLong(problems: Problem[], field: string, what: string, text: string, max: number) {
  const length = chars(text);
  if (length > max) problems.push({ field, message: `${what} is ${length} characters long; the most is ${max}.` });
}

/** Core's `one_line`: not empty, within `max`, and one line. */
function oneLine(problems: Problem[], field: string, what: string, text: string, max: number) {
  if (!text.trim()) problems.push({ field, message: `${what} is empty.` });
  else tooLong(problems, field, what, text, max);
  if (text.includes("\n")) problems.push({ field, message: `${what} must be one line.` });
}

/** Core's `Epic::problems`. */
export function epicProblems(epic: Epic): Problem[] {
  const problems: Problem[] = [];
  oneLine(problems, "title", "The title", epic.title, MAX_EPIC_TITLE_CHARS);
  tooLong(problems, "summary", "The summary", epic.summary ?? "", MAX_EPIC_SUMMARY_CHARS);
  if (epic.release != null) oneLine(problems, "release", "The version", epic.release, MAX_EPIC_RELEASE_CHARS);
  if (epic.anchor && epic.anchor.number === 0) problems.push({ field: "anchor.number", message: "The number must be above zero." });
  if (epic.items.length > MAX_EPIC_ITEMS) {
    problems.push({ field: "items", message: `There are ${epic.items.length} items; the most is ${MAX_EPIC_ITEMS}.` });
  }
  epic.items.forEach((join, index) => {
    const field = `items[${index}]`;
    if ((join.item.kind === "issue" || join.item.kind === "pullRequest") && join.item.number === 0) {
      problems.push({ field: `${field}.number`, message: "The number must be above zero." });
    }
    if (join.seen) problems.push(...sightingProblems(join.seen, `${field}.seen`, join.item));
    if (epic.items.slice(0, index).some((earlier) => sameItem(earlier.item, join.item))) {
      problems.push({ field, message: `The ${describeItem(join.item)} is listed twice.` });
    }
    if (join.item.kind === "issue" && epic.anchor && sameIssue(join.item, epic.anchor)) {
      problems.push({ field, message: `Issue ${issueText(epic.anchor)} is the epic itself, so it cannot also belong to it.` });
    }
  });
  if (epic.leftOut.length > MAX_EPIC_LEFT_OUT) {
    problems.push({ field: "leftOut", message: `There are ${epic.leftOut.length} items taken out; the most is ${MAX_EPIC_LEFT_OUT}.` });
  }
  return problems;
}

/** Core's `Observed::problems`. */
export function observedProblems(seen: EpicObserved, field: string): Problem[] {
  const problems: Problem[] = [];
  if (!seen.title.trim()) problems.push({ field: `${field}.title`, message: "The issue's title is empty." });
  else tooLong(problems, `${field}.title`, "The issue's title", seen.title, MAX_OBSERVED_TEXT_CHARS);
  if (seen.milestone != null) tooLong(problems, `${field}.milestone`, "The milestone", seen.milestone, MAX_OBSERVED_TEXT_CHARS);
  if (!seen.url.startsWith("https://github.com/")) {
    problems.push({ field: `${field}.url`, message: "The issue's address must start with https://github.com/." });
  }
  tooLong(problems, `${field}.url`, "The issue's address", seen.url, MAX_URL_CHARS);
  if (seen.subIssues && seen.subIssues.done > seen.subIssues.total) {
    problems.push({ field: `${field}.subIssues`, message: `${seen.subIssues.done} sub-issues are done, of only ${seen.subIssues.total}.` });
  }
  return problems;
}

/**
 * Core's `Category::put`: a new category, or `existing` with its title and
 * summary replaced. Who made it stays. What a person sets is held: the title
 * always, and the summary when they wrote one for a new category or changed
 * the one there was. The machine's change to a held field of `existing` is
 * not made.
 */
export function putCategory(
  existing: Category | null,
  name: CategoryName,
  title: string,
  summary: string | null | undefined,
  by: RoadmapSource,
  now: number,
): Category {
  let trimmed = title.trim();
  let text = summary?.trim() || null;
  const held = { title: existing?.held.title ?? false, summary: existing?.held.summary ?? false };
  if (isPerson(by)) {
    held.summary = existing ? held.summary || existing.summary !== text : text != null;
    held.title = true;
  } else if (existing) {
    if (held.title) trimmed = existing.title;
    if (held.summary) text = existing.summary;
  }
  const problems: Problem[] = [];
  oneLine(problems, "title", "The category's title", trimmed, MAX_CATEGORY_TITLE_CHARS);
  tooLong(problems, "summary", "The summary", text ?? "", MAX_CATEGORY_SUMMARY_CHARS);
  if (problems.length) throw invalid(problems);
  return {
    name,
    title: trimmed,
    summary: text,
    madeBy: existing ? existing.madeBy : by,
    held,
    createdAt: existing ? existing.createdAt : iso(now),
    updatedAt: iso(now),
  };
}

/** Core's `category_problem`: an epic's category has to be one the register holds. */
export function categoryProblem(category: CategoryName | null | undefined, known: readonly Category[]): Problem | null {
  if (!category || known.some((held) => held.name === category)) return null;
  return { field: "category", message: `There is no category named ${category}.` };
}

/** Core's `anchored_to`: the epic whose anchor is `issue`, other than `except`. */
export function anchoredTo(epics: readonly Epic[], issue: IssueRef, except: EpicId | null): Epic | null {
  return epics.find((epic) => epic.id !== except && epic.anchor != null && sameIssue(epic.anchor, issue)) ?? null;
}

/** Core's `holder_of`: the other epic an issue or a pull request already belongs to. */
export function holderOf(epics: readonly Epic[], item: EpicItem, except: EpicId): Epic | null {
  if (!inOneEpicOnly(item)) return null;
  return epics.find((epic) => epic.id !== except && hasItem(epic, item)) ?? null;
}

/** Core's `Epic::from_new`: open at version 1 with nothing joined. A person holds the title, and the summary, category, project, GitHub issue, areas and version they gave. */
export function epicFromNew(fresh: NewEpic, id: EpicId, by: RoadmapSource, now: number): Epic {
  const summary = fresh.summary?.trim() || null;
  const person = isPerson(by);
  const areas = areaSet(fresh.areas ?? []);
  const release = fresh.release == null ? null : cleanRelease(fresh.release);
  const epic: Epic = {
    id,
    title: fresh.title.trim(),
    summary,
    category: fresh.category ?? null,
    project: fresh.project ?? null,
    areas,
    release,
    anchor: fresh.anchor ?? null,
    items: [],
    leftOut: [],
    state: { state: "open" },
    madeBy: by,
    held: {
      title: person,
      summary: person && summary != null,
      category: person && fresh.category != null,
      state: false,
      project: person && fresh.project != null,
      anchor: person && fresh.anchor != null,
      areas: person && areas.length > 0,
      release: person && release != null,
    },
    observed: null,
    version: 1,
    createdAt: iso(now),
    updatedAt: iso(now),
  };
  const problems = epicProblems(epic);
  if (problems.length) throw invalid(problems);
  return epic;
}

/** Core's `title_from_issue`: the first line, cut to what a title holds. */
function titleFromIssue(title: string): string {
  const first = title.trim().split("\n")[0]?.trim() ?? "";
  return [...first].slice(0, MAX_EPIC_TITLE_CHARS).join("").trim();
}

/** Core's `Epic::from_issue`: the import. It starts open, or done when the issue was already closed, in no area; nothing is held. Only a person changes its state after. */
export function epicFromIssue(anchor: IssueRef, seen: EpicObserved, id: EpicId, now: number): Epic {
  let problems = observedProblems(seen, "observed");
  if (anchor.number === 0) problems.push({ field: "anchor.number", message: "The number must be above zero." });
  const epic: Epic = {
    id,
    title: titleFromIssue(seen.title),
    summary: null,
    category: null,
    project: anchor.repo,
    areas: [],
    release: null,
    anchor,
    items: [],
    leftOut: [],
    state: seen.open ? { state: "open" } : { state: "done", at: iso(now) },
    madeBy: { kind: "import" },
    held: { title: false, summary: false, category: false, state: false, project: false, anchor: false, areas: false, release: false },
    observed: seen,
    version: 1,
    createdAt: iso(now),
    updatedAt: iso(now),
  };
  if (problems.length === 0) problems = epicProblems(epic);
  if (problems.length) throw invalid(problems);
  return epic;
}

/** Core's `EpicField::label`. */
export const EPIC_FIELD_LABEL: Record<EpicField, string> = {
  title: "the title",
  summary: "the summary",
  category: "the category",
  project: "the project",
  anchor: "the GitHub issue",
  state: "the state",
  items: "what belongs to it",
  areas: "the areas",
  release: "the version",
};

/** Core's `Epic::holds`: every field a person can set. What belongs to the epic is not held as a whole. */
export function holds(epic: Epic, field: EpicField): boolean {
  return field === "items" ? false : (epic.held[field] ?? false);
}

/** Core's `EpicError::VersionConflict`, as the API says it. */
function checkVersion(epic: Epic, expected: number) {
  if (epic.version !== expected) {
    throw new DecisionsError({
      code: "version_conflict",
      message: `The epic has changed since it was read: it is at version ${epic.version}, not ${expected}.`,
      currentVersion: epic.version,
    });
  }
}

function setField(epic: Epic, change: EpicChange, now: number): Epic {
  switch (change.field) {
    case "title":
      return { ...epic, title: change.value.trim() };
    case "summary":
      return { ...epic, summary: change.value?.trim() || null };
    case "category":
      return { ...epic, category: change.value };
    case "project":
      return { ...epic, project: change.value };
    case "anchor": {
      const kept = epic.anchor != null && change.value != null && sameIssue(epic.anchor, change.value);
      const cleared = epic.anchor == null && change.value == null;
      // What was seen was seen of the old issue.
      return { ...epic, anchor: change.value, observed: kept || cleared ? epic.observed : null };
    }
    case "state":
      // Putting it in the state it is in keeps the time it got there.
      if (change.value === epic.state.state) return epic;
      return { ...epic, state: change.value === "open" ? { state: "open" } : { state: change.value, at: iso(now) } };
    case "areas":
      return { ...epic, areas: areaSet(change.value) };
    case "release":
      return { ...epic, release: change.value == null ? null : cleanRelease(change.value) };
  }
}

/**
 * Core's `Epic::apply`. A person's change is made and the field is then
 * held; the import's or the machine's change to a held field is skipped and
 * listed. One version for all the changes that were made; none when all
 * were skipped.
 */
export function applyEpicChanges(
  epic: Epic,
  changes: readonly EpicChange[],
  by: RoadmapSource,
  expectedVersion: number,
  now: number,
): { epic: Epic; skipped: EpicSkipped[] } {
  checkVersion(epic, expectedVersion);
  if (changes.length === 0) throw invalid([{ field: "changes", message: "There is nothing to change." }]);
  const person = isPerson(by);
  let changed = epic;
  const skipped: EpicSkipped[] = [];
  let made = 0;
  for (const change of changes) {
    const field = change.field;
    if (!person && holds(epic, field)) {
      skipped.push({ field, reason: `A person set ${EPIC_FIELD_LABEL[field]} by hand, so it is not changed automatically.` });
      continue;
    }
    changed = setField(changed, change, now);
    if (person) changed = { ...changed, held: { ...changed.held, [field]: true } };
    made += 1;
  }
  if (made === 0) return { epic, skipped };
  const problems = epicProblems(changed);
  if (problems.length) throw invalid(problems);
  return { epic: { ...changed, version: epic.version + 1, updatedAt: iso(now) }, skipped };
}

/** Core's `Epic::join`. */
export function joinItem(epic: Epic, item: EpicItem, by: RoadmapSource, expectedVersion: number, now: number): { epic: Epic; skipped: EpicSkipped | null } {
  checkVersion(epic, expectedVersion);
  if (hasItem(epic, item)) throw invalid([{ field: "item", message: sentence(`${describeItem(item)} is already in this epic`) }]);
  if (!isPerson(by) && epic.leftOut.some((left) => sameItem(left, item))) {
    return {
      epic,
      skipped: { field: "items", reason: `A person took the ${describeItem(item)} out of this epic, so it is not joined again automatically.` },
    };
  }
  if (epic.items.length >= MAX_EPIC_ITEMS) {
    throw invalid([{ field: "item", message: `This epic already has ${MAX_EPIC_ITEMS} items. Take one out, or make another epic.` }]);
  }
  const changed: Epic = {
    ...epic,
    leftOut: epic.leftOut.filter((left) => !sameItem(left, item)),
    items: [...epic.items, { item, by, at: iso(now) } as EpicJoin],
  };
  const last = `items[${changed.items.length - 1}]`;
  const problems = epicProblems(changed)
    .filter((problem) => problem.field.startsWith(last))
    .map((problem) => ({ field: `item${problem.field.slice(last.length)}`, message: problem.message }));
  if (problems.length) throw invalid(problems);
  return { epic: { ...changed, version: epic.version + 1, updatedAt: iso(now) }, skipped: null };
}

/**
 * Core's `Epic::leave`. Only a person takes something out: asked by the
 * import or the machine it is skipped, and nothing changes. A person's
 * take-out is remembered, and refused when `MAX_EPIC_LEFT_OUT` are remembered
 * already.
 */
export function leaveItem(
  epic: Epic,
  item: EpicItem,
  by: RoadmapSource,
  expectedVersion: number,
  now: number,
): { epic: Epic; skipped: EpicSkipped | null } {
  checkVersion(epic, expectedVersion);
  if (!hasItem(epic, item)) throw invalid([{ field: "item", message: sentence(`${describeItem(item)} is not in this epic`) }]);
  if (!isPerson(by)) {
    return { epic, skipped: { field: "items", reason: `Only a person takes something out of an epic, so the ${describeItem(item)} stays.` } };
  }
  const remember = !epic.leftOut.some((left) => sameItem(left, item));
  if (remember && epic.leftOut.length >= MAX_EPIC_LEFT_OUT) {
    throw invalid([
      {
        field: "item",
        message: `This epic already remembers ${MAX_EPIC_LEFT_OUT} items that people took out of it, which is the most. It cannot remember one more, so the ${describeItem(item)} stays.`,
      },
    ]);
  }
  return {
    epic: {
      ...epic,
      items: epic.items.filter((join) => !sameItem(join.item, item)),
      leftOut: remember ? [...epic.leftOut, item] : epic.leftOut,
      version: epic.version + 1,
      updatedAt: iso(now),
    },
    skipped: null,
  };
}

/** Core's `Observed::same_sight`. */
function sameSight(a: EpicObserved, b: EpicObserved): boolean {
  return (
    a.title === b.title &&
    a.open === b.open &&
    a.milestone === b.milestone &&
    a.url === b.url &&
    a.subIssues?.total === b.subIssues?.total &&
    a.subIssues?.done === b.subIssues?.done
  );
}

/**
 * Core's `Epic::see`: notes what an app saw of the anchor issue. It raises no
 * version, and nothing else of the epic follows the issue: not even its state
 * when the issue closes. Only a person marks an epic done.
 */
export function seeIssue(epic: Epic, seen: EpicObserved): { epic: Epic; changed: boolean } {
  if (epic.observed && Date.parse(epic.observed.observedAt) > Date.parse(seen.observedAt)) return { epic, changed: false };
  if (epic.observed && sameSight(epic.observed, seen)) return { epic, changed: false };
  return { epic: { ...epic, observed: seen }, changed: true };
}

/**
 * Core's `Epic::see_item`: notes what an app saw of an issue or a pull
 * request in the epic. Nothing for an item that is not in it, an older sight
 * is ignored, the same sight keeps the time it was first seen, and it raises
 * no version.
 */
export function seeItem(epic: Epic, item: EpicItem, seen: Sighting): { epic: Epic; changed: boolean } {
  if (!inOneEpicOnly(item)) return { epic, changed: false };
  const at = epic.items.findIndex((join) => sameItem(join.item, item));
  if (at < 0) return { epic, changed: false };
  const known = epic.items[at]!.seen;
  if (known && Date.parse(known.observedAt) > Date.parse(seen.observedAt)) return { epic, changed: false };
  if (known && sameItemSight(known, seen)) return { epic, changed: false };
  const items = epic.items.map((join, index) => (index === at ? { ...join, seen } : join));
  return { epic: { ...epic, items }, changed: true };
}

/** Core's `EpicItemReport::sighting`: the title cleaned as the grouping's input is (`clean_text`), cut to what is kept. */
export function reportSighting(report: EpicItemReport): Sighting {
  return {
    title: cleanText(report.title, MAX_OBSERVED_TEXT_CHARS),
    state: report.state,
    closedAt: report.closedAt,
    observedAt: report.observedAt,
  };
}

/**
 * Core's `Sighting::no_later_than` and `Observed::no_later_than`: the same
 * sight, seen no later than `now`, so an app whose clock runs ahead cannot
 * make every later sight look older.
 */
export function noLaterThan<T extends { observedAt: string }>(seen: T, now: number): T {
  return Date.parse(seen.observedAt) > now ? { ...seen, observedAt: new Date(now).toISOString() } : seen;
}

/** Core's `ReportEpicItemsRequest::problems`. */
export function itemReportProblems(items: readonly EpicItemReport[]): Problem[] {
  const problems: Problem[] = [];
  if (items.length > MAX_EPIC_ITEM_REPORTS) {
    problems.push({ field: "items", message: `There are ${items.length} items in this report; the most is ${MAX_EPIC_ITEM_REPORTS}.` });
  }
  items.forEach((report, index) => {
    const field = `items[${index}]`;
    if (report.item.kind === "issue" || report.item.kind === "pullRequest") {
      if (report.item.number === 0) problems.push({ field: `${field}.item.number`, message: "The number must be above zero." });
      problems.push(...sightingProblems(reportSighting(report), field, report.item));
    } else {
      problems.push({ field: `${field}.item`, message: "Only an issue or a pull request is seen on GitHub." });
    }
    if (items.slice(0, index).some((earlier) => sameItem(earlier.item, report.item))) {
      problems.push({ field, message: `The ${describeItem(report.item)} is listed twice.` });
    }
  });
  return problems;
}

/** Core's `Epic::category_removed`: null when the epic was not in that category. */
export function categoryRemoved(epic: Epic, name: CategoryName, now: number): Epic | null {
  if (epic.category !== name) return null;
  return { ...epic, category: null, held: { ...epic.held, category: false }, version: epic.version + 1, updatedAt: iso(now) };
}

/**
 * Core's `join_among`: joins an item to one epic among all of them. An issue
 * or a pull request that is in another epic is refused, with the other epic
 * named, unless a person asks to move it.
 */
export function joinAmong(
  epics: readonly Epic[],
  id: EpicId,
  item: EpicItem,
  by: RoadmapSource,
  expectedVersion: number,
  moveHere: boolean,
  now: number,
): { epics: Epic[]; skipped: EpicSkipped | null; movedFrom: EpicId | null } {
  const target = epics.find((epic) => epic.id === id);
  if (!target) throw new DecisionsError({ code: "not_found", message: `There is no epic ${id}.` });
  const joined = joinItem(target, item, by, expectedVersion, now);
  if (joined.skipped) return { epics: [...epics], skipped: joined.skipped, movedFrom: null };
  const other = holderOf(epics, item, id);
  let movedFrom: EpicId | null = null;
  let left: Epic | null = null;
  let target_ = joined.epic;
  if (other) {
    if (!(moveHere && isPerson(by))) {
      const message = sentence(
        `${describeItem(item)} is already in epic ${other.id}. An issue or a pull request belongs to one epic. Move it here to take it out of ${other.id}`,
      );
      throw new DecisionsError({ code: "invalid_transition", message, problems: [{ field: "move", message }] });
    }
    // What was seen of it on GitHub goes with it.
    const seen = other.items.find((join) => sameItem(join.item, item))?.seen;
    left = leaveItem(other, item, by, other.version, now).epic;
    movedFrom = other.id;
    if (seen) target_ = { ...target_, items: target_.items.map((join) => (sameItem(join.item, item) ? { ...join, seen } : join)) };
  }
  return {
    epics: epics.map((epic) => (epic.id === id ? target_ : left && epic.id === left.id ? left : epic)),
    skipped: null,
    movedFrom,
  };
}

/** True when `about` names the epic's GitHub issue. */
function namesAnchor(epic: Epic, about: { kind: string; repo?: string; number?: number }): boolean {
  const anchor = epic.anchor;
  return anchor != null && about.kind === "epic" && about.repo != null && same(about.repo, anchor.repo) && about.number === anchor.number;
}

/** Core's `decision_is_tied`: a decision of the team's register joined to the epic or blocking its GitHub issue, open or not. */
export function decisionIsTied(epic: Epic, d: Decision): boolean {
  // A restricted decision never is: the team's register does not hold it.
  return (
    d.id.startsWith("D-") &&
    (hasItem(epic, { kind: "decision", decision: d.id }) || d.links.some((link) => link.direction === "blocks" && namesAnchor(epic, link.target)))
  );
}

/** Core's `question_is_tied`: joined to the epic, or listing its GitHub issue in `blocks`, open or not. */
export function questionIsTied(epic: Epic, q: Question): boolean {
  return hasItem(epic, { kind: "question", question: q.id }) || q.blocks.some((about) => namesAnchor(epic, about));
}

/** Core's `expectation_is_tied`: joined to the epic, or listing its GitHub issue in `about`, open or not. */
export function expectationIsTied(epic: Epic, e: Expectation): boolean {
  return hasItem(epic, { kind: "expectation", expectation: e.id }) || e.about.some((about) => namesAnchor(epic, about));
}

/** Core's `in_the_way`: the open decisions, questions and expectations tied to the epic. */
export function inTheWay(
  epic: Epic,
  decisions: readonly Decision[],
  questions: readonly Question[],
  expectations: readonly Expectation[],
): InTheWay {
  return {
    decisions: decisions.filter((d) => isOpenStatus(d.status) && decisionIsTied(epic, d)).map((d) => d.id),
    questions: questions.filter((q) => isOpenQuestion(q) && questionIsTied(epic, q)).map((q) => q.id),
    expectations: expectations.filter((e) => isOpenExpectation(e) && expectationIsTied(epic, e)).map((e) => e.id),
  };
}

/** Core's `RoadmapWorld`: the records an epic's view is worked out from. */
export interface RoadmapWorld {
  decisions: readonly Decision[];
  questions: readonly Question[];
  expectations: readonly Expectation[];
}

// Core's `progress.rs`: where each item stands, and the counts.

type StateAt = { state: ItemState; at: string | null };

/** Core's `decision_state`: open while it waits for its answer; done once answered; dropped when withdrawn, replaced or not a decision. */
export function decisionState(d: Decision): StateAt {
  if (isOpenStatus(d.status)) return { state: "open", at: null };
  const kind = d.status.state;
  if (kind === "withdrawn" || kind === "replaced" || kind === "notADecision") return { state: "dropped", at: d.updatedAt };
  return { state: "done", at: d.outcome?.decidedAt ?? d.updatedAt };
}

/** Core's `Question::closed_at`: its first answer or its withdrawal. */
function questionClosedAt(q: Question): string | null {
  if (isOpenQuestion(q)) return null;
  return q.exchange.find((step) => step.kind === "answered" || step.kind === "withdrawn")?.at ?? q.updatedAt;
}

/** Core's `Expectation::closed_at`: the last step that declined, confirmed, missed or withdrew it. */
function expectationClosedAt(e: Expectation): string | null {
  if (isOpenExpectation(e)) return null;
  const closing = [...e.exchange]
    .reverse()
    .find((step) => step.kind === "declined" || step.kind === "confirmed" || step.kind === "missed" || step.kind === "withdrawn");
  return closing?.at ?? e.updatedAt;
}

/** Core's `question_state`: open while it is, done once answered, dropped when withdrawn. */
export function questionState(q: Question): StateAt {
  if (q.state.state === "answered") return { state: "done", at: questionClosedAt(q) };
  if (q.state.state === "withdrawn") return { state: "dropped", at: questionClosedAt(q) };
  return { state: "open", at: null };
}

/** Core's `expectation_state`: open while it is, done once met, dropped when it closed any other way. */
export function expectationState(e: Expectation): StateAt {
  if (isOpenExpectation(e)) return { state: "open", at: null };
  return { state: e.state.state === "met" ? "done" : "dropped", at: expectationClosedAt(e) };
}

/** Core's `github_item_state`: by what an app last saw; not seen until one reported it. */
export function githubItemState(join: EpicJoin): StateAt {
  if (!join.seen) return { state: "unseen", at: null };
  const state = githubProgress(join.seen.state);
  return { state, at: state === "open" ? null : join.seen.closedAt };
}

/** Core's `StateIndex::states_of`: where each of the epic's items stands, in the order joined. */
export function itemStatesOf(epic: Epic, world: RoadmapWorld): EpicItemState[] {
  return epic.items.map((join): EpicItemState => {
    const item = join.item;
    let found: StateAt = { state: "unseen", at: null };
    if (item.kind === "issue" || item.kind === "pullRequest") found = githubItemState(join);
    else if (item.kind === "decision") {
      const d = world.decisions.find((held) => held.id === item.decision);
      if (d) found = decisionState(d);
    } else if (item.kind === "question") {
      const q = world.questions.find((held) => held.id === item.question);
      if (q) found = questionState(q);
    } else {
      const e = world.expectations.find((held) => held.id === item.expectation);
      if (e) found = expectationState(e);
    }
    return { item, state: found.state, at: found.at };
  });
}

const emptyTally = (): Tally => ({ done: 0, open: 0, dropped: 0, unseen: 0 });

function addAll(into: Tally, from: Tally) {
  into.done += from.done;
  into.open += from.open;
  into.dropped += from.dropped;
  into.unseen += from.unseen;
}

/** Core's `Tally::total`. */
export function tallyTotal(tally: Tally): number {
  return tally.done + tally.open + tally.dropped + tally.unseen;
}

/** Core's `EpicProgress::of`. */
export function epicProgressOf(states: readonly EpicItemState[]): EpicProgress {
  const progress: EpicProgress = {
    all: emptyTally(),
    issues: emptyTally(),
    pullRequests: emptyTally(),
    decisions: emptyTally(),
    questions: emptyTally(),
    expectations: emptyTally(),
  };
  const kindOf: Record<EpicItem["kind"], keyof EpicProgress> = {
    issue: "issues",
    pullRequest: "pullRequests",
    decision: "decisions",
    question: "questions",
    expectation: "expectations",
  };
  for (const entry of states) {
    progress.all[entry.state] += 1;
    progress[kindOf[entry.item.kind]][entry.state] += 1;
  }
  return progress;
}

/** An empty `Rollup`: core's `Rollup::default`. */
export const emptyRollup = (): Rollup => ({
  areas: [],
  epics: { done: 0, open: 0, dropped: 0 },
  items: emptyTally(),
  emptyOpenEpics: 0,
  inTheWay: { decisions: [], questions: [], expectations: [] },
});

/**
 * Core's `Rollup::of`: what these epics add up to, with what is in the way
 * listed in filing order. Each epic's issues and pull requests come from its
 * progress; a decision, question or expectation counts once, however many of
 * the epics hold it.
 */
export function rollupOf(views: readonly EpicView[], world: RoadmapWorld): Rollup {
  const rollup = emptyRollup();
  const areas: RoadmapArea[] = [];
  const decisions = new Set<string>();
  const questions = new Set<string>();
  const expectations = new Set<string>();
  const shared = new Set<string>();
  for (const view of views) {
    areas.push(...effectiveAreas(view.epic).areas);
    rollup.epics[view.epic.state.state] += 1;
    addAll(rollup.items, view.progress.issues);
    addAll(rollup.items, view.progress.pullRequests);
    for (const entry of itemStatesOf(view.epic, world)) {
      if (inOneEpicOnly(entry.item)) continue;
      const id = describeItem(entry.item);
      if (shared.has(id)) continue;
      shared.add(id);
      rollup.items[entry.state] += 1;
    }
    if (isOpenEpic(view.epic) && view.epic.items.length === 0) rollup.emptyOpenEpics += 1;
    view.inTheWay.decisions.forEach((id) => decisions.add(id));
    view.inTheWay.questions.forEach((id) => questions.add(id));
    view.inTheWay.expectations.forEach((id) => expectations.add(id));
  }
  rollup.areas = areaSet(areas);
  rollup.inTheWay = {
    decisions: world.decisions.filter((d) => decisions.has(d.id)).map((d) => d.id),
    questions: world.questions.filter((q) => questions.has(q.id)).map((q) => q.id),
    expectations: world.expectations.filter((e) => expectations.has(e.id)).map((e) => e.id),
  };
  return rollup;
}

/** Core's `percent_done`: 100 for a done epic, none for a dropped one; for an open one its done items out of those that still count, rounded down. */
export function percentDone(state: Epic["state"]["state"], items: Tally): number | null {
  if (state === "done") return 100;
  if (state === "dropped") return null;
  const counted = items.done + items.open + items.unseen;
  return counted > 0 ? Math.floor((items.done * 100) / counted) : null;
}

/** Core's `EpicView::of`. */
export function epicViewOf(epic: Epic, world: RoadmapWorld, now: number, tree: Tree = new Tree(world.expectations)): EpicView {
  const today = dayOf(now);
  const way = inTheWay(epic, world.decisions, world.questions, world.expectations);
  const late = way.expectations.filter((id) => {
    const standing = tree.standing(id, today);
    return standing === "late" || standing === "atRisk";
  }).length;
  const { areas, guessed } = effectiveAreas(epic);
  const planned = effectiveRelease(epic);
  const progress = epicProgressOf(itemStatesOf(epic, world));
  return {
    epic,
    inTheWay: way,
    lateExpectations: late,
    counts: {
      issues: epic.items.filter((join) => join.item.kind === "issue").length,
      pullRequests: epic.items.filter((join) => join.item.kind === "pullRequest").length,
    },
    areas,
    areasGuessed: guessed,
    release: planned.release,
    releaseGuessed: planned.guessed,
    progress,
    percent: percentDone(epic.state.state, progress.all),
  };
}

/** Core's `EpicFilter::allows`. */
export function allowsEpic(show: EpicFilter, epic: Epic): boolean {
  return show === "all" || (show === "open") === isOpenEpic(epic);
}

const folded = (text: string) => text.toLowerCase();
const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The title of a decision, a question or an expectation the register holds: core's `Records::title_of`. */
function recordTitle(item: EpicItem, world: RoadmapWorld): string | null {
  if (item.kind === "decision") return world.decisions.find((d) => d.id === item.decision)?.question.trim() ?? null;
  if (item.kind === "question") return world.questions.find((q) => q.id === item.question)?.question.trim() ?? null;
  if (item.kind === "expectation") return world.expectations.find((e) => e.id === item.expectation)?.what.trim() ?? null;
  return null;
}

/**
 * Core's `tasks_of`: everything that belongs to one epic, each with its title
 * and where it stands. What is left first, in the order joined; then what is
 * done, newest first and those with no day last; last what was dropped.
 */
export function tasksOf(epic: Epic, world: RoadmapWorld): PartItem[] {
  const states = itemStatesOf(epic, world);
  const entries = epic.items.map(
    (join, index): PartItem => ({
      epic: epic.id,
      item: join.item,
      title: join.seen ? join.seen.title : recordTitle(join.item, world),
      state: states[index].state,
      at: states[index].at,
    }),
  );
  const key = (entry: PartItem) => (entry.at == null ? Number.NEGATIVE_INFINITY : Date.parse(entry.at));
  const below = (entry: PartItem) => (entry.at == null ? 0 : subMillisecondNanos(entry.at));
  const done = entries.filter((entry) => entry.state === "done").sort((a, b) => key(b) - key(a) || below(b) - below(a));
  return [...entries.filter((entry) => entry.state === "open" || entry.state === "unseen"), ...done, ...entries.filter((entry) => entry.state === "dropped")];
}

/**
 * Core's `ReleaseView::all`: `views`, already in the order to list epics in,
 * laid out by version. A version is one whatever its case, written the way
 * that sorts first. Those with an open epic come first, in `releaseOrder`;
 * then those with none; last the epics with no version. One whose every epic
 * `show` hides is left out.
 */
export function releasesOf(views: readonly EpicView[], show: EpicFilter, world: RoadmapWorld): ReleaseView[] {
  const groups: { release: string | null; members: EpicView[] }[] = [];
  for (const view of views) {
    const name = view.release ?? null;
    const group = groups.find((held) => (held.release == null ? name == null : name != null && folded(held.release) === folded(name)));
    if (!group) groups.push({ release: name, members: [view] });
    else {
      if (name != null && group.release != null && name < group.release) group.release = name;
      group.members.push(view);
    }
  }
  const hasOpen = (members: EpicView[]) => members.some((view) => isOpenEpic(view.epic));
  groups.sort((a, b) => {
    if (a.release == null || b.release == null) return Number(a.release == null) - Number(b.release == null);
    return Number(hasOpen(b.members)) - Number(hasOpen(a.members)) || releaseOrder(a.release, b.release);
  });
  const out: ReleaseView[] = [];
  for (const { release, members } of groups) {
    const epics = members.filter((view) => allowsEpic(show, view.epic)).map((view) => view.epic.id);
    if (epics.length === 0) continue;
    const counted = members.filter((view) => view.epic.state.state !== "dropped").map((view) => view.percent ?? 0);
    const percent = counted.length ? Math.floor(counted.reduce((sum, share) => sum + share, 0) / counted.length) : null;
    out.push({ release, epics, rollup: rollupOf(members, world), percent });
  }
  return out;
}

/**
 * Core's `PartDetail::of`: the done items of every epic of a part, oldest
 * first and those with no day last; the open items and those not read yet of
 * its open epics, epic by epic; its open epics with nothing in them; and
 * whether the viewer decides an open decision in its way. A decision, question
 * or expectation in several of its epics is listed once.
 */
export function partDetailOf(epics: readonly Epic[], inTheWay: InTheWay, world: RoadmapWorld, viewer: Login): PartDetail {
  const done: PartItem[] = [];
  const left: PartItem[] = [];
  const emptyEpics: EpicId[] = [];
  // What is in several epics is listed once, under the first that lists it.
  const listed = new Set<string>();
  for (const epic of epics) {
    if (isOpenEpic(epic) && epic.items.length === 0) emptyEpics.push(epic.id);
    const states = itemStatesOf(epic, world);
    epic.items.forEach((join, index) => {
      const shared = !inOneEpicOnly(join.item);
      if (shared && listed.has(describeItem(join.item))) return;
      const { state, at } = states[index];
      const entry = (): PartItem => ({ epic: epic.id, item: join.item, title: join.seen ? join.seen.title : recordTitle(join.item, world), state, at });
      const list = state === "done" ? done : (state === "open" || state === "unseen") && isOpenEpic(epic) ? left : null;
      if (!list) return;
      list.push(entry());
      if (shared) listed.add(describeItem(join.item));
    });
  }
  // Oldest first, those with no day last; the sort is stable. Core orders to the nanosecond, so the
  // digits below the millisecond break a tie that `Date.parse` cannot see.
  const key = (entry: PartItem) => (entry.at == null ? Number.POSITIVE_INFINITY : Date.parse(entry.at));
  const below = (entry: PartItem) => (entry.at == null ? 0 : subMillisecondNanos(entry.at));
  done.sort((a, b) => key(a) - key(b) || below(a) - below(b));
  const yours = inTheWay.decisions.some((id) => {
    const decision = world.decisions.find((d) => d.id === id);
    return decision != null && isOpenStatus(decision.status) && same(decision.decider, viewer);
  });
  return { done, left, emptyEpics, yours };
}

/**
 * Core's `RoadmapView::of`, `RoadmapView::read` and `with_grouping`:
 * categories by title; inside, open epics first, then by title; only the
 * epics in `area` when one is given, and then only the categories with one;
 * each part's rollup over every epic of it in that area, whatever `show` lets
 * through; each part's detail for `detailFor` when it is given (a read with
 * `detail`); the epics by version when `byRelease` is given (a read with
 * `releases`); and the latest run of the automatic grouping as
 * `groupingEngine.ts` views it, when there has been one.
 */
export function roadmapViewOf(
  categories: readonly Category[],
  epics: readonly Epic[],
  show: EpicFilter,
  world: RoadmapWorld,
  now: number,
  lastGrouping: LastGrouping | null = null,
  area: RoadmapArea | null = null,
  detailFor: Login | null = null,
  /** A read with `releases`: lay the epics out by version too, only those in `category` when one is given. */
  byRelease: { category: CategoryName | null } | null = null,
): RoadmapView {
  const tree = new Tree(world.expectations);
  const ordered = [...categories].sort((a, b) => byText(folded(a.title), folded(b.title)) || byText(a.name, b.name));
  const counted = epics
    .filter((epic) => area == null || effectiveAreas(epic).areas.includes(area))
    .sort(
      (a, b) =>
        Number(isOpenEpic(b)) - Number(isOpenEpic(a)) || byText(folded(a.title), folded(b.title)) || epicNumber(a.id) - epicNumber(b.id),
    )
    .map((epic) => epicViewOf(epic, world, now, tree));
  const inACategory = (epic: Epic) => epic.category != null && categories.some((category) => category.name === epic.category);
  const part = (wanted: (epic: Epic) => boolean) => {
    const views = counted.filter((view) => wanted(view.epic));
    const rollup = rollupOf(views, world);
    const detail =
      detailFor == null
        ? undefined
        : partDetailOf(
            views.map((view) => view.epic),
            rollup.inTheWay,
            world,
            detailFor,
          );
    return { shown: views.filter((view) => allowsEpic(show, view.epic)), rollup, detail };
  };
  const sections: CategoryView[] = [];
  for (const category of ordered) {
    const { shown, rollup, detail } = part((epic) => epic.category === category.name);
    // With an area, a category with no epic in it is left out.
    if (area == null || rollup.epics.done + rollup.epics.open + rollup.epics.dropped > 0) {
      sections.push(detail ? { category, epics: shown, rollup, detail } : { category, epics: shown, rollup });
    }
  }
  const loose = part((epic) => !inACategory(epic));
  return {
    categories: sections,
    uncategorized: loose.shown,
    uncategorizedRollup: loose.rollup,
    ...(loose.detail ? { uncategorizedDetail: loose.detail } : {}),
    ...(byRelease
      ? {
          releases: releasesOf(
            counted.filter((view) => byRelease.category == null || view.epic.category === byRelease.category),
            show,
            world,
          ),
        }
      : {}),
    lastGrouping,
  };
}

// ---------------------------------------------------------------------------
// The automatic grouping, as far as reading the roadmap needs it: the latest
// run as a screen shows it, and when the next may start (`roadmap/grouping.rs`
// `allowed_at`, `api/grouping.rs` `LastGrouping::of`). The rest of the
// grouping's rules are in `groupingEngine.ts`, loaded when a run is started.

// Core's `limits.rs`.
export const GROUPING_EVERY_HOURS = 20;
export const GROUPING_BY_PERSON_EVERY_HOURS = 1;

/** Core's `HOLD_RAN_OUT`. */
export const HOLD_RAN_OUT = "The computer that ran it stopped reporting, and its hold ran out.";

const HOUR = 3_600_000;

/** Core's `GroupingRun::holds_at`: in flight, and its computer's hold has not run out. */
export function holdsAt(run: GroupingRun, now: number): boolean {
  return run.state.state === "running" && now < Date.parse(run.claim.expiresAt);
}

/** Core's `GroupingRun::grouped_nothing`: it failed with no thread ever started for it, as its computer said. */
export function groupedNothing(run: GroupingRun): boolean {
  return run.noThread && run.state.state === "failed";
}

/**
 * Core's `allowed_at`: when the next run may start after `latest`. Every
 * start that had, or may have had, a thread counts, whoever asked for it and
 * however it ended: one that starts by itself waits 20 hours after it, one a
 * person asks for waits 1 hour. After a run that failed with no thread ever
 * started, the next one waits that 1 hour too, whoever asks. While `latest`
 * runs, no other starts before its hold ends.
 */
export function allowedAt(latest: GroupingRun | null, byPerson: boolean): number | null {
  if (!latest) return null;
  const short = byPerson || groupedNothing(latest);
  const afterGap = Date.parse(latest.startedAt) + (short ? GROUPING_BY_PERSON_EVERY_HOURS : GROUPING_EVERY_HOURS) * HOUR;
  return latest.state.state === "running" ? Math.max(afterGap, Date.parse(latest.claim.expiresAt)) : afterGap;
}

/** Core's `LastGrouping::of`: the run as a screen shows it. A run whose computer went away shows as failed. */
export function lastGroupingOf(run: GroupingRun, now: number): LastGrouping {
  const later = (byPerson: boolean) => {
    const at = allowedAt(run, byPerson);
    return at != null && at > now ? iso(at) : null;
  };
  const gone = run.state.state === "running" && !holdsAt(run, now);
  return {
    id: run.id,
    startedBy: run.startedBy,
    computer: run.claim.computer,
    requestedByPerson: run.requestedByPerson,
    startedAt: run.startedAt,
    state: gone ? { state: "failed", error: HOLD_RAN_OUT, at: run.claim.expiresAt } : run.state,
    candidates: run.input.candidates.length,
    leftOutCount: run.input.leftOutCount,
    untrustedCount: run.input.untrustedCount,
    nextAllowedAt: later(false),
    nextByPersonAt: later(true),
  };
}

/** The nanoseconds below the millisecond of an RFC 3339 time: "…:00.123456789Z" gives 456789. */
export function subMillisecondNanos(iso: string): number {
  const fraction = /\.(\d+)/.exec(iso)?.[1] ?? "";
  return Number(`${fraction}000000000`.slice(3, 9));
}
