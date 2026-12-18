// The mock backend's copy of core's rules for the roadmap
// (`crates/decisions-core/src/roadmap/`): how an epic and a category are made
// (`mod.rs`), every way an epic changes and what the import and the automatic
// grouping may not change (`change.rs`), what is in an epic's way (`way.rs`),
// and the views worked out for a caller (`api/roadmap.rs`). Only the mock uses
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
  EpicObserved,
  EpicSkipped,
  EpicView,
  Expectation,
  InTheWay,
  IssueRef,
  NewEpic,
  Problem,
  Question,
  GroupingRun,
  LastGrouping,
  RoadmapSource,
  RoadmapView,
} from "../types";
import { isOpenStatus } from "./engine";
import { dayOf, invalid, isOpen as isOpenExpectation, Tree } from "./expectationEngine";
import { isOpenQuestion } from "./questionEngine";

// Core's `limits.rs`.
export const MAX_EPIC_TITLE_CHARS = 120;
export const MAX_EPIC_SUMMARY_CHARS = 2000;
export const MAX_EPIC_ITEMS = 500;
export const MAX_EPIC_LEFT_OUT = 500;
export const MAX_CATEGORY_TITLE_CHARS = 100;
export const MAX_CATEGORY_SUMMARY_CHARS = 1000;
export const MAX_EPIC_ISSUE_REPORTS = 500;
export const MAX_OBSERVED_TEXT_CHARS = 300;
export const MAX_URL_CHARS = 2000;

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
  if (epic.anchor && epic.anchor.number === 0) problems.push({ field: "anchor.number", message: "The number must be above zero." });
  if (epic.items.length > MAX_EPIC_ITEMS) {
    problems.push({ field: "items", message: `There are ${epic.items.length} items; the most is ${MAX_EPIC_ITEMS}.` });
  }
  epic.items.forEach((join, index) => {
    const field = `items[${index}]`;
    if ((join.item.kind === "issue" || join.item.kind === "pullRequest") && join.item.number === 0) {
      problems.push({ field: `${field}.number`, message: "The number must be above zero." });
    }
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

/** Core's `Epic::from_new`: open at version 1 with nothing joined. A person holds the title, and the summary, category, project and GitHub issue they gave. */
export function epicFromNew(fresh: NewEpic, id: EpicId, by: RoadmapSource, now: number): Epic {
  const summary = fresh.summary?.trim() || null;
  const person = isPerson(by);
  const epic: Epic = {
    id,
    title: fresh.title.trim(),
    summary,
    category: fresh.category ?? null,
    project: fresh.project ?? null,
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

/** Core's `Epic::from_issue`: the import. Open, or done when the issue is closed; nothing is held. */
export function epicFromIssue(anchor: IssueRef, seen: EpicObserved, id: EpicId, now: number): Epic {
  let problems = observedProblems(seen, "observed");
  if (anchor.number === 0) problems.push({ field: "anchor.number", message: "The number must be above zero." });
  const epic: Epic = {
    id,
    title: titleFromIssue(seen.title),
    summary: null,
    category: null,
    project: anchor.repo,
    anchor,
    items: [],
    leftOut: [],
    state: seen.open ? { state: "open" } : { state: "done", at: iso(now) },
    madeBy: { kind: "import" },
    held: { title: false, summary: false, category: false, state: false, project: false, anchor: false },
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
};

/** Core's `Epic::holds`: every field a person can set. What belongs to the epic is not held as a whole. */
export function holds(epic: Epic, field: EpicField): boolean {
  return field === "items" ? false : epic.held[field];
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
    items: [...epic.items, { item, by, at: iso(now) }],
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
 * version. A closed issue marks an open epic done, which does, unless a person
 * holds the state.
 */
export function seeIssue(epic: Epic, seen: EpicObserved, now: number): { epic: Epic; changed: boolean } {
  let next = epic;
  let changed = false;
  if (epic.observed && Date.parse(epic.observed.observedAt) > Date.parse(seen.observedAt)) return { epic, changed: false };
  if (!epic.observed || !sameSight(epic.observed, seen)) {
    next = { ...next, observed: seen };
    changed = true;
  }
  if (next.observed && !next.observed.open && isOpenEpic(next) && !next.held.state) {
    next = { ...next, state: { state: "done", at: iso(now) }, version: next.version + 1, updatedAt: iso(now) };
    changed = true;
  }
  return { epic: next, changed };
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
  if (other) {
    if (!(moveHere && isPerson(by))) {
      const message = sentence(
        `${describeItem(item)} is already in epic ${other.id}. An issue or a pull request belongs to one epic. Move it here to take it out of ${other.id}`,
      );
      throw new DecisionsError({ code: "invalid_transition", message, problems: [{ field: "move", message }] });
    }
    left = leaveItem(other, item, by, other.version, now).epic;
    movedFrom = other.id;
  }
  return {
    epics: epics.map((epic) => (epic.id === id ? joined.epic : left && epic.id === left.id ? left : epic)),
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

/** Core's `EpicView::of`. */
export function epicViewOf(epic: Epic, world: RoadmapWorld, now: number, tree: Tree = new Tree(world.expectations)): EpicView {
  const today = dayOf(now);
  const way = inTheWay(epic, world.decisions, world.questions, world.expectations);
  const late = way.expectations.filter((id) => {
    const standing = tree.standing(id, today);
    return standing === "late" || standing === "atRisk";
  }).length;
  return {
    epic,
    inTheWay: way,
    lateExpectations: late,
    counts: {
      issues: epic.items.filter((join) => join.item.kind === "issue").length,
      pullRequests: epic.items.filter((join) => join.item.kind === "pullRequest").length,
    },
  };
}

/** Core's `EpicFilter::allows`. */
export function allowsEpic(show: EpicFilter, epic: Epic): boolean {
  return show === "all" || (show === "open") === isOpenEpic(epic);
}

const folded = (text: string) => text.toLowerCase();
const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/**
 * Core's `RoadmapView::of` and `with_grouping`: categories by title; inside,
 * open epics first, then by title; and the latest run of the automatic
 * grouping as `groupingEngine.ts` views it, when there has been one.
 */
export function roadmapViewOf(
  categories: readonly Category[],
  epics: readonly Epic[],
  show: EpicFilter,
  world: RoadmapWorld,
  now: number,
  lastGrouping: LastGrouping | null = null,
): RoadmapView {
  const tree = new Tree(world.expectations);
  const ordered = [...categories].sort((a, b) => byText(folded(a.title), folded(b.title)) || byText(a.name, b.name));
  const shown = epics
    .filter((epic) => allowsEpic(show, epic))
    .sort(
      (a, b) =>
        Number(isOpenEpic(b)) - Number(isOpenEpic(a)) || byText(folded(a.title), folded(b.title)) || epicNumber(a.id) - epicNumber(b.id),
    );
  const inACategory = (epic: Epic) => epic.category != null && categories.some((category) => category.name === epic.category);
  const view = (epic: Epic) => epicViewOf(epic, world, now, tree);
  return {
    categories: ordered.map(
      (category): CategoryView => ({ category, epics: shown.filter((epic) => epic.category === category.name).map(view) }),
    ),
    uncategorized: shown.filter((epic) => !inACategory(epic)).map(view),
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
