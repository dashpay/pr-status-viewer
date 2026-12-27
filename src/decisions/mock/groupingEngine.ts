// The mock backend's copy of core's rules for the automatic grouping of the
// roadmap (`crates/decisions-core/src/roadmap/grouping.rs`): when a run may
// start, what makes a report unusable, the five things a report may do, and
// what is skipped: because a person holds it or took it out, because the epic
// is closed or has its areas already, because the report joined the candidate
// before, or because a new epic names a repository the thread was not given. Only the mock
// uses this; the UI shows what the backend's `lastGrouping` says and never
// works a rule out itself. Every refusal carries core's code and core's
// sentence.
//
// It is loaded when a grouping run is first started, not with the roadmap:
// reading the roadmap needs only the run's view, which is in
// `roadmapEngine.ts`.
//
// A report can only add. There is no step here for removing, renaming,
// closing or moving anything, as there is none in core.
//
// The current time is always a parameter, as in core.

import { DecisionsError } from "../api";
import type {
  Category,
  CategoryName,
  Epic,
  EpicId,
  EpicItem,
  GroupingCandidate,
  GroupingInput,
  GroupingOutcome,
  GroupingReport,
  GroupingRun,
  GroupingSkipCounts,
  GroupingSkipKind,
  Login,
  Problem,
  Repo,
  RoadmapArea,
  RoadmapSource,
} from "../types";
import { ROADMAP_AREAS } from "../types";
import { invalid } from "./expectationEngine";
import {
  applyEpicChanges,
  areaSet,
  epicFromNew,
  allowedAt,
  groupedNothing,
  hasItem,
  holdsAt,
  isCategoryName,
  isOpenEpic,
  joinAmong,
  lastGroupingOf,
  putCategory,
  GROUPING_BY_PERSON_EVERY_HOURS,
  GROUPING_EVERY_HOURS,
  HOLD_RAN_OUT,
  MAX_CATEGORY_SUMMARY_CHARS,
  MAX_CATEGORY_TITLE_CHARS,
  MAX_EPIC_SUMMARY_CHARS,
  MAX_EPIC_TITLE_CHARS,
} from "./roadmapEngine";

// Core's `limits.rs`.
export const MAX_GROUPING_NEW_CATEGORIES = 10;
export const MAX_GROUPING_NEW_EPICS = 30;
export const MAX_GROUPING_JOINS = 400;
export const MAX_GROUPING_CATEGORY_SETTINGS = 100;
export const MAX_GROUPING_AREA_SETTINGS = 100;
export const MAX_GROUPING_NOTES_CHARS = 1000;
export const MAX_GROUPING_KEY_CHARS = 40;
export const MAX_GROUPING_PROBLEMS = 50;
export const MAX_GROUPING_CANDIDATES = 300;
export const MAX_GROUPING_TITLE_CHARS = 200;
export const MAX_FAILURE_CHARS = 2000;
export const GROUPING_LEASE_SECONDS = 3 * 3600;

// The run as a screen shows it, and when the next may start, are read with
// every roadmap, so they live with the roadmap's other views.
export { GROUPING_BY_PERSON_EVERY_HOURS, GROUPING_EVERY_HOURS, HOLD_RAN_OUT, allowedAt, groupedNothing, holdsAt, lastGroupingOf };

/** Core's `SkipKind::ALL`: every reason, in the order they are listed to people. */
export const SKIP_KINDS: readonly GroupingSkipKind[] = [
  "held",
  "takenOut",
  "inAnotherEpic",
  "alreadyThere",
  "closedEpic",
  "joinedTwice",
  "unknownCategory",
  "unknownProject",
  "areasSet",
  "refused",
];

const MACHINE: RoadmapSource = { kind: "machine" };
const iso = (ms: number) => new Date(ms).toISOString();
const chars = (text: string) => [...text].length;
const noSkips = (): GroupingSkipCounts => ({
  held: 0,
  takenOut: 0,
  inAnotherEpic: 0,
  alreadyThere: 0,
  closedEpic: 0,
  joinedTwice: 0,
  unknownCategory: 0,
  unknownProject: 0,
  refused: 0,
  areasSet: 0,
});

/** A time as core's sentences write it: `2026-12-17 12:00:00 UTC`. */
function utcText(ms: number): string {
  return `${iso(ms).replace("T", " ").replace(/\.000Z$|Z$/, "")} UTC`;
}

function refuse(code: "invalid_transition" | "not_allowed" | "not_found", message: string): DecisionsError {
  return new DecisionsError({ code, message });
}

// ---------------------------------------------------------------------------
// Text that reaches the thread.

const HIDDEN = /[­​-‏‪-‮⁠-⁤⁦-⁩﻿]/u;
// Control characters, as core's `char::is_control` knows them.
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001F\u007F-\u009F]/u;
// eslint-disable-next-line no-control-regex
const GAP = /[\s\u0000-\u001F\u007F-\u009F]/u;

/** Core's `clean_text`: one line, no control character, no backtick, no hidden character, cut to `max`. */
export function cleanText(text: string, max: number): string {
  let clean = "";
  let gap = false;
  for (const c of text) {
    if (c === "`" || HIDDEN.test(c)) continue;
    if (GAP.test(c)) {
      gap = clean !== "";
      continue;
    }
    if (gap) {
      clean += " ";
      gap = false;
    }
    clean += c;
  }
  return [...clean].slice(0, max).join("").trimEnd();
}

/** Core's `clean_title`. */
export const cleanTitle = (title: string) => cleanText(title, MAX_GROUPING_TITLE_CHARS);

/** Core's `plain_text`: trimmed, no control character but the line break, no hidden character, cut to `max`. */
export function plainText(text: string, max: number): string {
  return [...text.trim()]
    .filter((c) => c === "\n" || !(CONTROL.test(c) || HIDDEN.test(c)))
    .slice(0, max)
    .join("");
}

/** Core's `is_trusted_author`: the repository's owner, a member of its organization, or a collaborator. */
export function isTrustedAuthor(association: string): boolean {
  return association === "OWNER" || association === "MEMBER" || association === "COLLABORATOR";
}

/** Core's `item_ref`: how a report names an item in a join. */
export function itemRef(item: EpicItem): string {
  switch (item.kind) {
    case "issue":
    case "pullRequest":
      return `${item.repo}#${item.number}`;
    case "decision":
      return item.decision;
    case "question":
      return item.question;
    case "expectation":
      return item.expectation;
  }
}

/** Core's `Candidate::item`. Null when the reference does not read as one of its kind. */
export function candidateItem(candidate: GroupingCandidate): EpicItem | null {
  const onGitHub = () => {
    const at = candidate.ref.lastIndexOf("#");
    const number = Number(candidate.ref.slice(at + 1));
    const repo = candidate.ref.slice(0, at);
    return at > 0 && Number.isInteger(number) && number > 0 && /^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo) ? { repo, number } : null;
  };
  switch (candidate.kind) {
    case "issue":
    case "pullRequest": {
      const found = onGitHub();
      return found ? { kind: candidate.kind, ...found } : null;
    }
    case "decision":
      return /^[DSL]-[1-9][0-9]*$/.test(candidate.ref) ? { kind: "decision", decision: candidate.ref } : null;
    case "question":
      return /^Q-[1-9][0-9]*$/.test(candidate.ref) ? { kind: "question", question: candidate.ref } : null;
    case "expectation":
      return /^E-[1-9][0-9]*$/.test(candidate.ref) ? { kind: "expectation", expectation: candidate.ref } : null;
  }
}

/**
 * What the thread is given, from the roadmap as it stands and the things
 * offered for grouping. One that is in an epic already is no candidate. A
 * small stand-in for core's `build_input`, which also reads the register's
 * own decisions, questions and expectations: the mock offers its own list.
 */
export function inputOf(
  categories: readonly Category[],
  epics: readonly Epic[],
  offered: readonly GroupingCandidate[],
  untrustedCount = 0,
): GroupingInput {
  const free = offered
    .map((candidate) => ({ ...candidate, title: cleanTitle(candidate.title) }))
    .filter((candidate) => {
      const item = candidateItem(candidate);
      return candidate.title !== "" && item != null && !epics.some((epic) => hasItem(epic, item));
    });
  return {
    categories: categories.map((category) => ({ name: category.name, title: category.title, summary: category.summary })),
    epics: epics.map((epic) => ({
      id: epic.id,
      title: epic.title,
      summary: epic.summary,
      category: epic.category,
      project: epic.project,
      areas: epic.areas ?? [],
      state: epic.state.state,
      items: epic.items.length,
      examples: [],
    })),
    candidates: free.slice(0, MAX_GROUPING_CANDIDATES),
    leftOutCount: Math.max(0, free.length - MAX_GROUPING_CANDIDATES),
    untrustedCount,
  };
}

// ---------------------------------------------------------------------------
// A run, and when one may start.

/** Core's `check_start`, refused with core's sentence, which says when a run may start. */
export function checkStart(latest: GroupingRun | null, byPerson: boolean, now: number): void {
  if (!latest) return;
  if (holdsAt(latest, now)) {
    throw refuse(
      "invalid_transition",
      `${capital(latest.claim.computer)} is grouping the roadmap now, and holds that until ${utcText(Date.parse(latest.claim.expiresAt))}.`,
    );
  }
  const allowed = allowedAt(latest, byPerson);
  if (allowed != null && now < allowed) {
    const why = byPerson
      ? "A person may ask for a grouping once the last one is an hour old."
      : groupedNothing(latest)
        ? "That run failed before a thread was started for it, so the next one may start once it is an hour old."
        : "It is grouped by itself at most once every 20 hours for the whole team.";
    throw refuse(
      "invalid_transition",
      `The roadmap was last grouped at ${utcText(Date.parse(latest.startedAt))}. ${why} The next run may start at ${utcText(allowed)}.`,
    );
  }
}

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** Core's `GroupingRun::start`: held for three hours, and refused when there is nothing to group. */
export function startRun(
  id: string,
  startedBy: Login,
  device: string,
  computer: string,
  requestedByPerson: boolean,
  input: GroupingInput,
  now: number,
): GroupingRun {
  if (input.candidates.length === 0) throw refuse("invalid_transition", "There is nothing to group: everything is in an epic already.");
  return {
    id,
    startedBy,
    requestedByPerson,
    startedAt: iso(now),
    claim: { device, computer, claimedAt: iso(now), expiresAt: iso(now + GROUPING_LEASE_SECONDS * 1000) },
    state: { state: "running" },
    thread: null,
    model: null,
    noThread: false,
    input,
  };
}

/** Core's `GroupingRun::give_up_if_expired`. The run as it is after, and whether it changed. */
export function giveUpIfExpired(run: GroupingRun, now: number): GroupingRun {
  if (run.state.state !== "running" || now < Date.parse(run.claim.expiresAt)) return run;
  return { ...run, state: { state: "failed", error: HOLD_RAN_OUT, at: iso(now) } };
}

/** Core's `GroupingRun::check_holder`: only the computer that holds a run in flight reports on it. */
export function checkHolder(run: GroupingRun, device: string): void {
  if (run.state.state !== "running") throw refuse("invalid_transition", "This grouping run is already over.");
  if (run.claim.device !== device) {
    throw refuse("not_allowed", `${capital(run.claim.computer)} holds this grouping run, not the computer that is reporting.`);
  }
}

/** Core's `GroupingRun::finish`. */
export function finishRun(run: GroupingRun, device: string, outcome: GroupingOutcome, notes: string, thread: string, model: string, now: number): GroupingRun {
  checkHolder(run, device);
  return {
    ...run,
    state: { state: "done", outcome, notes: plainText(notes, MAX_GROUPING_NOTES_CHARS), finishedAt: iso(now) },
    thread,
    model: model.trim(),
  };
}

/** Core's `GroupingRun::fail`. */
export function failRun(run: GroupingRun, device: string, error: string, thread: string | null, now: number): GroupingRun {
  checkHolder(run, device);
  return {
    ...run,
    state: { state: "failed", error: [...error.trim()].slice(0, MAX_FAILURE_CHARS).join(""), at: iso(now) },
    thread: thread ?? run.thread,
  };
}

/** Core's `GroupingRun::fail_unstarted`: it failed before any thread was started for it, and its computer is sure of that. */
export function failUnstarted(run: GroupingRun, device: string, error: string, now: number): GroupingRun {
  return { ...failRun(run, device, error, null, now), noThread: true };
}

// ---------------------------------------------------------------------------
// The report.

/** One thing a checked report asks for. These four are everything the automatic grouping can do. */
export type GroupingStep =
  | { do: "makeCategory"; name: CategoryName; title: string; summary: string | null }
  | {
      do: "makeEpic";
      key: string;
      title: string;
      summary: string | null;
      category: CategoryName | null;
      /** Always a repository the input names. */
      project: Repo | null;
      /** The report named a repository the input does not name: the epic is made with no project, and that is counted. */
      unknownProject: boolean;
    }
  | { do: "setAreas"; epic: EpicId; areas: RoadmapArea[] }
  | { do: "setCategory"; epic: EpicId; category: CategoryName }
  | { do: "join"; epic: { existing: EpicId } | { made: string }; item: EpicItem };

const shown = (text: string) => cleanText(text, 40);
const isEpicId = (text: string) => /^R-[1-9][0-9]*$/.test(text);
const isRepo = (text: string) => /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?\/[A-Za-z0-9._-]{1,100}$/.test(text);
const isKey = (text: string) => chars(text) <= MAX_GROUPING_KEY_CHARS && isCategoryName(text);

/** Core's `GroupingReport::read`: the steps in the order they are applied, and every problem of the report's shape. */
function read(report: GroupingReport, input: GroupingInput): { steps: GroupingStep[]; problems: Problem[] } {
  const problems: Problem[] = [];
  const steps: GroupingStep[] = [];
  const add = (field: string, message: string) => problems.push({ field, message });
  const count = (field: string, what: string, length: number, max: number) => {
    if (length > max) add(field, `There are ${length} ${what}; the most is ${max}.`);
  };
  const atMost = (field: string, what: string, text: string, max: number) => {
    if (chars(text) > max) add(field, `${what} is ${chars(text)} characters long; the most is ${max}.`);
  };
  const oneLine = (field: string, what: string, text: string, max: number) => {
    if (!text.trim()) add(field, `${what} is empty.`);
    else atMost(field, what, text, max);
    if (text.includes("\n")) add(field, `${what} must be one line.`);
  };
  count("newCategories", "new categories", report.newCategories.length, MAX_GROUPING_NEW_CATEGORIES);
  count("newEpics", "new epics", report.newEpics.length, MAX_GROUPING_NEW_EPICS);
  count("joins", "joins", report.joins.length, MAX_GROUPING_JOINS);
  count("categoriesSet", "category settings", report.categoriesSet.length, MAX_GROUPING_CATEGORY_SETTINGS);
  count("areasSet", "area settings", (report.areasSet ?? []).length, MAX_GROUPING_AREA_SETTINGS);
  atMost("notes", "The notes", report.notes.trim(), MAX_GROUPING_NOTES_CHARS);

  const names: string[] = [];
  report.newCategories.forEach((fresh, index) => {
    const field = `newCategories[${index}]`;
    // What a report says is kept as plain text: a title on one line, with no backtick.
    const title = cleanText(fresh.title, Infinity);
    const summary = plainText(fresh.summary, Infinity) || null;
    const name = fresh.name.trim();
    oneLine(`${field}.title`, "The category's title", title, MAX_CATEGORY_TITLE_CHARS);
    atMost(`${field}.summary`, "The summary", summary ?? "", MAX_CATEGORY_SUMMARY_CHARS);
    if (!isCategoryName(name)) {
      add(`${field}.name`, `"${shown(fresh.name)}" is not a category name: 1 to 39 lower-case letters, digits or hyphens.`);
    } else if (names.includes(name)) {
      add(`${field}.name`, `The category ${name} is made twice.`);
    } else {
      names.push(name);
      steps.push({ do: "makeCategory", name, title, summary });
    }
  });

  // The repositories the run was given, by their lower-case form: a new epic can be about one of these and no other.
  const projects = new Map<string, Repo>();
  for (const given of [...input.candidates, ...input.epics]) {
    if (given.project != null && !projects.has(given.project.toLowerCase())) projects.set(given.project.toLowerCase(), given.project);
  }
  const keys: string[] = [];
  report.newEpics.forEach((fresh, index) => {
    const field = `newEpics[${index}]`;
    const key = fresh.key.trim();
    const title = cleanText(fresh.title, Infinity);
    const summary = plainText(fresh.summary, Infinity) || null;
    let fits = true;
    if (!isKey(key)) {
      add(`${field}.key`, `"${shown(key)}" is not a key: 1 to 39 lower-case letters, digits or hyphens.`);
      fits = false;
    } else if (keys.includes(key)) {
      add(`${field}.key`, `The key ${key} is used twice.`);
      fits = false;
    } else {
      keys.push(key);
    }
    oneLine(`${field}.title`, "The title", title, MAX_EPIC_TITLE_CHARS);
    atMost(`${field}.summary`, "The summary", summary ?? "", MAX_EPIC_SUMMARY_CHARS);
    const category = fresh.category.trim() || null;
    if (category != null && !isCategoryName(category)) {
      add(`${field}.category`, `"${shown(category)}" is not a category name.`);
      fits = false;
    }
    const named = fresh.project.trim() || null;
    if (named != null && !isRepo(named)) {
      add(`${field}.project`, `"${shown(named)}" is not a repository as owner/name.`);
      fits = false;
    }
    // As the input spells it, or not at all.
    const project = named != null ? (projects.get(named.toLowerCase()) ?? null) : null;
    if (fits) steps.push({ do: "makeEpic", key, title, summary, category, project, unknownProject: named != null && project == null });
  });

  const known = new Set(input.epics.map((epic) => epic.id));
  const set: string[] = [];
  report.categoriesSet.forEach((setting, index) => {
    const field = `categoriesSet[${index}]`;
    const epic = setting.epic.trim();
    const category = setting.category.trim();
    let fits = true;
    if (!isEpicId(epic)) {
      add(`${field}.epic`, `"${shown(setting.epic)}" is not the id of an epic, such as R-3.`);
      fits = false;
    } else if (!known.has(epic)) {
      add(`${field}.epic`, `Epic ${epic} was not in the input.`);
      fits = false;
    } else if (set.includes(epic)) {
      add(`${field}.epic`, `Epic ${epic} is put in a category twice.`);
      fits = false;
    }
    if (!isCategoryName(category)) {
      add(`${field}.category`, `"${shown(setting.category)}" is not a category name.`);
      fits = false;
    }
    if (fits) {
      set.push(epic);
      steps.push({ do: "setCategory", epic, category });
    }
  });

  const given: string[] = [];
  (report.areasSet ?? []).forEach((setting, index) => {
    const field = `areasSet[${index}]`;
    const epic = setting.epic.trim();
    let fits = true;
    if (!isEpicId(epic)) {
      add(`${field}.epic`, `"${shown(setting.epic)}" is not the id of an epic, such as R-3.`);
      fits = false;
    } else if (!known.has(epic)) {
      add(`${field}.epic`, `Epic ${epic} was not in the input.`);
      fits = false;
    } else if (given.includes(epic)) {
      add(`${field}.epic`, `Epic ${epic} is given its areas twice.`);
      fits = false;
    }
    const areas: RoadmapArea[] = [];
    for (const word of setting.areas) {
      const area = ROADMAP_AREAS.find((known) => known === word.trim().toLowerCase());
      if (area) areas.push(area);
      else add(`${field}.areas`, `"${shown(word)}" is not an area: mobile, platform or core.`);
    }
    if (setting.areas.length === 0) add(`${field}.areas`, "Name at least one area.");
    if (fits && areas.length > 0 && areas.length === setting.areas.length) {
      given.push(epic);
      steps.push({ do: "setAreas", epic, areas: areaSet(areas) });
    }
  });

  const candidates = new Map(input.candidates.map((candidate) => [candidate.ref, candidate]));
  report.joins.forEach((join, index) => {
    const field = `joins[${index}]`;
    const named = join.epic.trim();
    let epic: { existing: EpicId } | { made: string } | null = null;
    if (isEpicId(named)) {
      if (known.has(named)) epic = { existing: named };
      else add(`${field}.epic`, `Epic ${named} was not in the input.`);
    } else if (keys.includes(named)) {
      epic = { made: named };
    } else {
      add(`${field}.epic`, `"${shown(named)}" is neither an epic of the input nor the key of a new epic.`);
    }
    const candidate = candidates.get(join.item.trim());
    const item = candidate ? candidateItem(candidate) : null;
    if (!item) add(`${field}.item`, `"${shown(join.item)}" was not among the candidates. Only what was given can be grouped.`);
    if (epic && item) steps.push({ do: "join", epic, item });
  });
  return { steps, problems: problems.slice(0, MAX_GROUPING_PROBLEMS) };
}

/** Core's `GroupingReport::problems`: what makes the whole report unusable, checked against the input its run was given. */
export function reportProblems(report: GroupingReport, input: GroupingInput): Problem[] {
  return read(report, input).problems;
}

/** Core's `GroupingReport::steps`: categories, epics, category settings, area settings, joins. Refused with every problem when it has one. */
export function reportSteps(report: GroupingReport, input: GroupingInput): GroupingStep[] {
  const { steps, problems } = read(report, input);
  if (problems.length) throw invalid(problems);
  return steps;
}

// ---------------------------------------------------------------------------
// Applying a report.

/** The roadmap after a report was applied, and what it did. */
export interface Applied {
  categories: Category[];
  epics: Epic[];
  outcome: GroupingOutcome;
  /** The epics that were there before and are different now. */
  changed: EpicId[];
}

/** The total of the skip counts: core's `SkipCounts::total`. */
export function skippedTotal(skipped: GroupingSkipCounts): number {
  return SKIP_KINDS.reduce((sum, kind) => sum + skipped[kind], 0);
}

/**
 * Core's `apply`: each step as the machine, through the rules every other
 * change goes through. A step that is not allowed is skipped and counted, and
 * the rest go on. A category that exists is never changed; an epic's category
 * a person holds stays; an item a person took out of an epic is not joined to
 * it again; an issue or a pull request in another epic stays there; nothing is
 * joined to an epic that is done or dropped; and a candidate the report has
 * joined once is not joined again. A new epic whose repository the input did
 * not name is made with no project, and that is counted too.
 */
export function applySteps(
  steps: readonly GroupingStep[],
  startCategories: readonly Category[],
  startEpics: readonly Epic[],
  firstNumber: number,
  leftAlone: number,
  now: number,
): Applied {
  let categories = [...startCategories];
  let epics = [...startEpics];
  const outcome: GroupingOutcome = {
    categoriesMade: [],
    epicsMade: [],
    joined: 0,
    categoriesSet: 0,
    areasSet: 0,
    leftAlone,
    skipped: noSkips(),
  };
  const changed: EpicId[] = [];
  const made = new Map<string, EpicId>();
  // The candidates this report has joined to an epic, as a report names them.
  const joined = new Set<string>();
  let number = Math.max(1, firstNumber);
  const skip = (kind: GroupingSkipKind) => {
    outcome.skipped[kind] += 1;
  };
  const touch = (id: EpicId) => {
    if (!outcome.epicsMade.includes(id) && !changed.includes(id)) changed.push(id);
  };
  for (const step of steps) {
    if (step.do === "makeCategory") {
      if (categories.some((category) => category.name === step.name)) {
        skip("alreadyThere");
        continue;
      }
      try {
        categories = [...categories, putCategory(null, step.name, step.title, step.summary, MACHINE, now)];
        outcome.categoriesMade.push(step.name);
      } catch {
        skip("refused");
      }
    } else if (step.do === "makeEpic") {
      // The epic is still made, with no project.
      if (step.unknownProject) skip("unknownProject");
      let category = step.category;
      if (category != null && !categories.some((held) => held.name === category)) {
        // The epic is still made, in no category.
        skip("unknownCategory");
        category = null;
      }
      const id = `R-${number}`;
      try {
        epics = [...epics, epicFromNew({ title: step.title, summary: step.summary, category, project: step.project, anchor: null }, id, MACHINE, now)];
        number += 1;
        made.set(step.key, id);
        outcome.epicsMade.push(id);
      } catch {
        skip("refused");
      }
    } else if (step.do === "setCategory") {
      if (!categories.some((held) => held.name === step.category)) {
        skip("unknownCategory");
        continue;
      }
      const found = epics.find((epic) => epic.id === step.epic);
      if (!found) {
        skip("refused");
        continue;
      }
      if (found.category === step.category) {
        skip("alreadyThere");
        continue;
      }
      try {
        const applied = applyEpicChanges(found, [{ field: "category", value: step.category }], MACHINE, found.version, now);
        if (applied.skipped.length) {
          skip("held");
          continue;
        }
        epics = epics.map((epic) => (epic.id === found.id ? applied.epic : epic));
        outcome.categoriesSet += 1;
        touch(found.id);
      } catch {
        skip("refused");
      }
    } else if (step.do === "setAreas") {
      const found = epics.find((epic) => epic.id === step.epic);
      if (!found) {
        skip("refused");
        continue;
      }
      // The machine only adds: never to an epic that has areas, or whose areas a person holds.
      if ((found.areas ?? []).length > 0 || found.held.areas) {
        skip("areasSet");
        continue;
      }
      try {
        const applied = applyEpicChanges(found, [{ field: "areas", value: step.areas }], MACHINE, found.version, now);
        if (applied.skipped.length) {
          skip("areasSet");
          continue;
        }
        epics = epics.map((epic) => (epic.id === found.id ? applied.epic : epic));
        outcome.areasSet += 1;
        touch(found.id);
      } catch {
        skip("refused");
      }
    } else {
      const named = itemRef(step.item).toLowerCase();
      if (joined.has(named)) {
        // One report joins a candidate once.
        skip("joinedTwice");
        continue;
      }
      const id = "existing" in step.epic ? step.epic.existing : made.get(step.epic.made);
      const target = id ? epics.find((epic) => epic.id === id) : undefined;
      if (!id || !target) {
        // The epic was not made, so there is nothing to join to.
        skip("refused");
        continue;
      }
      if (!isOpenEpic(target)) {
        skip("closedEpic");
        continue;
      }
      if (hasItem(target, step.item)) {
        skip("alreadyThere");
        continue;
      }
      try {
        const result = joinAmong(epics, id, step.item, MACHINE, target.version, false, now);
        if (result.skipped) {
          skip("takenOut");
          continue;
        }
        epics = result.epics;
        joined.add(named);
        outcome.joined += 1;
        touch(id);
      } catch (e) {
        skip(e instanceof DecisionsError && e.code === "invalid_transition" ? "inAnotherEpic" : "refused");
      }
    }
  }
  return { categories, epics, outcome, changed };
}
