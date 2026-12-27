// Words for the roadmap: core's own labels for an epic's state
// (`EpicState::label`), an area (`Area::label`) and where an item stands
// (`ItemState::label`), and plain sentences for what the backend sends. Pure.
// Nothing here decides a rule: what is in an epic's way, how much belongs to
// it, its areas, where each item stands and what a category adds up to are
// the backend's `EpicView` and `Rollup`.

import { relativeAgo } from "../../lib/format";
import type {
  EpicItem,
  EpicObserved,
  EpicStateKind,
  EpicView,
  GroupingOutcome,
  GroupingSkipCounts,
  GroupingSkipKind,
  IssueRef,
  ItemCounts,
  ItemState,
  LastGrouping,
  RoadmapArea,
  RoadmapSource,
  Rollup,
  RunnerSettings,
  SubIssues,
  Tally,
} from "../types";
import { parseLinkInput } from "./linkInput";
import { countText, githubUrl, sameLogin } from "./text";

/** Core's `EpicState::label`: the words on the pill beside an epic. */
export const EPIC_STATE_LABEL: Record<EpicStateKind, string> = {
  open: "Open",
  done: "Done",
  dropped: "Dropped",
};

/** The states an epic can be put in, in the order a form offers them. */
export const EPIC_STATES: readonly EpicStateKind[] = ["open", "done", "dropped"];

/** Core's `Area::label`: the word for each area. */
export const ROADMAP_AREA_LABEL: Record<RoadmapArea, string> = {
  mobile: "Mobile",
  platform: "Platform",
  core: "Core",
};

/** The area drop-down's choice for every area. */
export const ALL_AREAS_LABEL = "All areas";

/** Core's `ItemState::label`: where one thing that belongs to an epic stands. */
export const ITEM_STATE_LABEL: Record<ItemState, string> = {
  done: "Done",
  open: "Open",
  dropped: "Dropped",
  unseen: "Not read yet",
};

/** Said beside areas that were guessed, because none were set. */
export const AREAS_GUESSED = "guessed from its project";

/** Under the areas in the edit form: what none checked means. */
export const AREAS_HINT = "Leave all unchecked to guess the area from the epic's project.";

/** "Mobile, Platform". */
export function areasText(areas: readonly RoadmapArea[]): string {
  return areas.map((area) => ROADMAP_AREA_LABEL[area]).join(", ");
}

/** An epic's areas as its page says them: "Mobile, Platform", or "Platform (guessed from its project)". */
export function epicAreasText(view: Pick<EpicView, "areas" | "areasGuessed">): string {
  const text = areasText(view.areas);
  return view.areasGuessed ? `${text} (${AREAS_GUESSED})` : text;
}

/** How many of everything are in each state, as "3 of 8 done", or null for nothing at all. */
export function doneText(tally: Tally): string | null {
  const total = tally.done + tally.open + tally.dropped + tally.unseen;
  return total ? `${tally.done} of ${total} done` : null;
}

/** What a category adds up to, as one line: "3 of 15 epics done · 41 of 59 items done". */
export function rollupText(rollup: Rollup): string {
  const epics = rollup.epics.done + rollup.epics.open + rollup.epics.dropped;
  const items = rollup.items.done + rollup.items.open + rollup.items.dropped + rollup.items.unseen;
  const parts = [`${rollup.epics.done} of ${countText(epics, "epic", "epics")} done`];
  if (items) parts.push(`${rollup.items.done} of ${countText(items, "item", "items")} done`);
  return parts.join(" · ");
}

/** A day as an item's state says it: "18 Dec 2026". */
function dayOf(iso: string): string | null {
  const t = Date.parse(iso);
  if (!Number.isFinite(t)) return null;
  return new Date(t).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

/** Where an item stands, in words: "Done 18 Dec 2026", "Dropped", "Open", "Not read yet". A done one says when. */
export function itemStateText(state: ItemState, at: string | null): string {
  const day = state === "done" && at ? dayOf(at) : null;
  return day ? `${ITEM_STATE_LABEL[state]} ${day}` : ITEM_STATE_LABEL[state];
}

/** The tag on an epic nobody made by hand: "Grouped automatically", "From GitHub". None for a person's. */
export function sourceTag(source: RoadmapSource): string | null {
  if (source.kind === "machine") return "Grouped automatically";
  if (source.kind === "import") return "From GitHub";
  return null;
}

/** Who made an epic or a category, in a sentence: "sam", "you", "the import from GitHub". */
export function sourceText(source: RoadmapSource, me: string | null = null): string {
  if (source.kind === "machine") return "the automatic grouping";
  if (source.kind === "import") return "the import from GitHub";
  return sameLogin(source.login, me) ? "you" : source.login;
}

/** Who joined an item: "Joined automatically", "From GitHub", "Joined by sam", "Joined by you". */
export function joinedByText(by: RoadmapSource, me: string | null = null): string {
  if (by.kind === "machine") return "Joined automatically";
  if (by.kind === "import") return "From GitHub";
  return `Joined by ${sameLogin(by.login, me) ? "you" : by.login}`;
}

/** "2 decisions, 1 question, 1 expectation in its way", or null when nothing is. */
export function inTheWayText(view: Pick<EpicView, "inTheWay">): string | null {
  const way = view.inTheWay;
  const parts = [
    way.decisions.length ? countText(way.decisions.length, "decision", "decisions") : null,
    way.questions.length ? countText(way.questions.length, "question", "questions") : null,
    way.expectations.length ? countText(way.expectations.length, "expectation", "expectations") : null,
  ].filter((part): part is string => part != null);
  return parts.length ? `${parts.join(", ")} in its way` : null;
}

/** "1 late or at risk", or null when no expectation in its way is. */
export function lateText(view: Pick<EpicView, "lateExpectations">): string | null {
  return view.lateExpectations > 0 ? `${view.lateExpectations} late or at risk` : null;
}

/** "2 issues, 1 pull request", or null when neither belongs to it. */
export function belongsText(counts: ItemCounts): string | null {
  const parts = [
    counts.issues ? countText(counts.issues, "issue", "issues") : null,
    counts.pullRequests ? countText(counts.pullRequests, "pull request", "pull requests") : null,
  ].filter((part): part is string => part != null);
  return parts.length ? parts.join(", ") : null;
}

/** "3 of 8 sub-issues done". */
export function subIssuesText(sub: SubIssues): string {
  return `${sub.done} of ${sub.total} ${sub.total === 1 ? "sub-issue" : "sub-issues"} done`;
}

/**
 * What was last seen of an epic's GitHub issue, in a few words: "Closed on
 * GitHub", or its milestone, then its sub-issue progress. Empty when nothing
 * worth saying was seen.
 */
export function observedParts(observed: EpicObserved | null): string[] {
  if (!observed) return [];
  const parts: string[] = [];
  if (!observed.open) parts.push("Closed on GitHub");
  else if (observed.milestone) parts.push(`Milestone ${observed.milestone}`);
  if (observed.subIssues) parts.push(subIssuesText(observed.subIssues));
  return parts;
}

/** `owner/name#123`. */
export function issueText(issue: IssueRef): string {
  return `${issue.repo}#${issue.number}`;
}

/** The kinds of item, in the order an epic's page lists them, with the heading of each. */
export const ITEM_GROUPS: readonly { kind: EpicItem["kind"]; title: string }[] = [
  { kind: "issue", title: "Issues" },
  { kind: "pullRequest", title: "Pull requests" },
  { kind: "decision", title: "Decisions" },
  { kind: "question", title: "Questions" },
  { kind: "expectation", title: "Expectations" },
];

/** An item as its reference: `owner/name#123`, or the id of a decision, a question or an expectation. */
export function itemText(item: EpicItem): string {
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

/** An item in a sentence: "issue dashpay/platform#7100", "decision D-5". Core's `Item::describe`. */
export function itemSentence(item: EpicItem): string {
  const kind = item.kind === "pullRequest" ? "pull request" : item.kind;
  return `${kind} ${itemText(item)}`;
}

/** Where an issue or a pull request is on GitHub. null for what lives in the register. */
export function itemUrl(item: EpicItem): string | null {
  if (item.kind === "issue") return githubUrl(item.repo, item.number, "issues");
  if (item.kind === "pullRequest") return githubUrl(item.repo, item.number, "pull");
  return null;
}

/** What "Add something" takes, said once under the field. */
export const ITEM_INPUT_HINT = "An issue or pull request as owner/name#123 or its github.com link, or an id such as D-12, Q-3 or E-7.";

/**
 * The item a person typed, or a sentence saying what is wrong with its
 * shape. An id names a decision, a question or an expectation. A github.com
 * link says by itself whether it is an issue or a pull request; a short
 * reference is taken as `shortIs`. Only the shape is checked here: the
 * backend checks the rest.
 */
export function parseItemInput(text: string, shortIs: "issue" | "pullRequest" = "issue"): EpicItem | string {
  const value = text.trim();
  if (!value) return "Enter what to add: an issue or pull request, or an id such as D-12.";
  const id = value.toUpperCase();
  if (/^[DSL]-[1-9][0-9]*$/.test(id)) return { kind: "decision", decision: id };
  if (/^Q-[1-9][0-9]*$/.test(id)) return { kind: "question", question: id };
  if (/^E-[1-9][0-9]*$/.test(id)) return { kind: "expectation", expectation: id };
  if (/^R-[1-9][0-9]*$/.test(id)) return "An epic cannot belong to another epic.";
  const target = parseLinkInput(shortIs, value);
  if (typeof target === "string") return "Use owner/name#123, a github.com link, or an id such as D-12, Q-3 or E-7.";
  if (target.kind === "issue" || target.kind === "pullRequest") return { kind: target.kind, repo: target.repo, number: target.number };
  return "Use owner/name#123, a github.com link, or an id such as D-12, Q-3 or E-7.";
}

/** The GitHub issue a person typed for an epic: null for nothing, or a sentence saying what is wrong with its shape. */
export function parseIssueInput(text: string): IssueRef | string | null {
  if (!text.trim()) return null;
  const target = parseLinkInput("issue", text);
  if (typeof target === "string") return "Use owner/name#123 or the issue's github.com link.";
  if (target.kind === "pullRequest") return "That is a pull request. An epic is a GitHub issue.";
  if (target.kind !== "issue") return "Use owner/name#123 or the issue's github.com link.";
  return { repo: target.repo, number: target.number };
}

/** A short name for a category made from its title: "Core platform" gives `core-platform`. */
export function categoryNameFrom(title: string): string {
  return title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 39)
    .replace(/-+$/, "");
}

// ---------------------------------------------------------------------------
// The automatic grouping: words for what the backend's `lastGrouping` says.

/** Core's `SkipKind::label`, in core's order: why a step of a grouping report was not made. */
export const GROUPING_SKIP_LABEL: Record<GroupingSkipKind, string> = {
  held: "A person set the category by hand",
  takenOut: "A person took it out of that epic",
  inAnotherEpic: "It is in another epic already",
  alreadyThere: "It was there already",
  closedEpic: "The epic is done or dropped",
  joinedTwice: "The report joined it more than once",
  unknownCategory: "The category does not exist",
  unknownProject: "The repository was not in what the thread was given",
  areasSet: "The epic's areas were set already",
  refused: "Another rule refused it",
};

/** Core's `SkipKind::ALL`: the reasons in the order they are listed. */
export const GROUPING_SKIP_KINDS = Object.keys(GROUPING_SKIP_LABEL) as GroupingSkipKind[];

/** How many steps of a report were skipped in all. */
export function skippedTotal(skipped: GroupingSkipCounts): number {
  return GROUPING_SKIP_KINDS.reduce((sum, kind) => sum + skipped[kind], 0);
}

/** "2 epics made, 14 items joined, 5 left alone, 3 skipped". A category it made comes first. */
export function groupingCountsText(outcome: GroupingOutcome): string {
  const parts = [
    outcome.categoriesMade.length ? `${countText(outcome.categoriesMade.length, "category", "categories")} made` : null,
    `${countText(outcome.epicsMade.length, "epic", "epics")} made`,
    `${countText(outcome.joined, "item", "items")} joined`,
    `${outcome.leftAlone} left alone`,
    `${skippedTotal(outcome.skipped)} skipped`,
  ];
  return parts.filter((part): part is string => part != null).join(", ");
}

/**
 * The one line about the latest grouping run: "Grouped automatically 3 h ago
 * by sam: 2 epics made, 14 items joined, 5 left alone, 3 skipped", "Grouping
 * now…", or "The last grouping failed: …".
 */
export function groupingLine(last: LastGrouping, now: number, me: string | null = null): string {
  const who = sameLogin(last.startedBy, me) ? "you" : last.startedBy;
  if (last.state.state === "running") return `Grouping now… Started ${relativeAgo(last.startedAt, now) ?? "just now"} by ${who}.`;
  if (last.state.state === "failed") return `The last grouping failed: ${last.state.error}`;
  const ago = relativeAgo(last.state.finishedAt, now) ?? "just now";
  return `Grouped automatically ${ago} by ${who}: ${groupingCountsText(last.state.outcome)}`;
}

/** What a run left out, as sentences: who wrote it, and how many were too many. Always two, so that zero is said too. */
export function groupingLeftOutLines(last: Pick<LastGrouping, "candidates" | "untrustedCount" | "leftOutCount">): string[] {
  return [
    `${countText(last.candidates, "candidate was", "candidates were")} given to the thread.`,
    `${countText(last.untrustedCount, "issue or pull request was", "issues or pull requests were")} left out because someone outside the project wrote ${last.untrustedCount === 1 ? "it" : "them"}.`,
    `${last.leftOutCount} more ${last.leftOutCount === 1 ? "was" : "were"} left out because there were too many.`,
  ];
}

/** The skip reasons that happened, each with its count: "A person took it out of that epic: 2". */
export function groupingSkipLines(skipped: GroupingSkipCounts): string[] {
  return GROUPING_SKIP_KINDS.filter((kind) => skipped[kind] > 0).map((kind) => `${GROUPING_SKIP_LABEL[kind]}: ${skipped[kind]}`);
}

/** Why "Group now" cannot be pressed, as one sentence, or null when it can. `runner` is null until its settings are read. */
export function groupNowBlocked(last: LastGrouping | null, runner: RunnerSettings | null, now: number): string | null {
  if (!runner) return "Reading this computer's settings…";
  if (!runner.enabled) return "Turn on “This computer carries out decisions” in the Decisions settings to group the roadmap here.";
  if (!runner.groupRoadmap) return "Turn on “Group the roadmap on this computer” in the Decisions settings to group the roadmap here.";
  if (!last) return null;
  if (last.state.state === "running") return "A grouping is running now. Wait for it to end.";
  const at = last.nextByPersonAt ? Date.parse(last.nextByPersonAt) : NaN;
  if (Number.isFinite(at) && at > now) {
    const minutes = Math.max(1, Math.round((at - now) / 60_000));
    return `The last grouping started less than an hour ago. You can ask again in ${countText(minutes, "minute", "minutes")}.`;
  }
  return null;
}
