// Words for the Decisions area: labels for core's values and plain sentences
// for what the backend sends. Pure. Nothing here decides a rule: importance,
// order, letters, the plan's summary and the allowed next statuses all come
// from the backend's view; this file only says them in words.

import type {
  ActionKind,
  ActionView,
  Answer,
  ClosedByAgent,
  Confidence,
  ConnectionState,
  Decision,
  DecisionOption,
  DecisionView,
  DeferUntil,
  Direction,
  Event,
  Grading,
  Level,
  LinkTarget,
  LogEntry,
  Login,
  MovedByAgent,
  RecordedByAgent,
  OptionEffort,
  Scores,
  StaleReason,
  Status,
  StatusKind,
  Visibility,
} from "../types";
import { relativeAgo } from "../../lib/format";

export const LEVEL_LABEL: Record<Level, string> = {
  critical: "Critical",
  high: "High",
  medium: "Medium",
  low: "Low",
};

/** Core's `StatusKind::label`. */
export const STATUS_LABEL: Record<StatusKind, string> = {
  draft: "Draft",
  grading: "Grading",
  needsYou: "Needs you",
  decided: "Decided",
  carriedOut: "Carried out",
  done: "Done",
  deferred: "Deferred",
  withdrawn: "Withdrawn",
  replaced: "Replaced",
  notADecision: "Not a decision",
};

/**
 * Core's `StatusKind::is_open`: draft, grading, needs you and deferred. Used
 * to ask the backend for open decisions and to tell which links stand in a
 * pull request's way.
 */
export const OPEN_STATUSES: readonly StatusKind[] = ["draft", "grading", "needsYou", "deferred"];

/** The `status` query value for every open decision. */
export const OPEN_STATUS_FILTER = OPEN_STATUSES.join(",");

export function isOpen(status: Status): boolean {
  return OPEN_STATUSES.includes(status.state);
}

/**
 * Whether a grading can be asked for: the decision waits for its answer and
 * is not put aside. The register's `Ctx::ask_for_grading` rule; the register
 * checks again.
 */
export function canAskForGrading(status: Status): boolean {
  return status.state === "needsYou" || status.state === "grading" || status.state === "draft";
}

/**
 * Who asked for the grading that has not arrived, or null when none waits:
 * the latest of the history's "gradingRequested", "graded" and "grading
 * cancelled" events is a request, and this is who made it. The history is oldest first, as the
 * store keeps it. Nothing else ever queues a grading, and its job is for the
 * computers of whoever asked, so this is the waiting job as the page can see
 * it.
 */
export function gradingAskedBy(history: readonly LogEntry[] | undefined): Login | null {
  for (let i = (history?.length ?? 0) - 1; i >= 0; i--) {
    const event = history![i].event;
    if (event.kind === "graded" || isGradingCancelled(event)) return null;
    if (event.kind === "gradingRequested") return event.who.login;
  }
  return null;
}

/**
 * True for the history line that says the grading that waited was
 * cancelled: a `statusChanged` event whose detail carries
 * `gradingCancelled: true` (core's `Event::is_grading_cancelled`). It has no
 * kind of its own, so that older clients still read the history.
 */
export function isGradingCancelled(event: Pick<Event, "detail">): boolean {
  const detail = event.detail;
  return typeof detail === "object" && detail !== null && (detail as { gradingCancelled?: unknown }).gradingCancelled === true;
}

/** True when a grading was asked for and has not arrived (see `gradingAskedBy`). */
export function gradingAskedFor(history: readonly LogEntry[] | undefined): boolean {
  return gradingAskedBy(history) !== null;
}

/**
 * Where a grading came from, for the line under "The grader's reasoning":
 * " on Sam's Mac Studio (sam)", " handed in by sam" without a computer, and
 * nothing for a grading kept before this was recorded.
 */
export function gradedOnText(grading: Pick<Grading, "gradedBy">): string {
  const by = grading.gradedBy;
  if (!by) return "";
  return by.computer ? ` on ${by.computer} (${by.login})` : `, handed in by ${by.login}`;
}

export const EFFORT_LABEL: Record<OptionEffort, string> = {
  none: "Nothing to do",
  small: "Small: hours",
  medium: "Medium: days",
  large: "Large: weeks or more",
};

export const CONFIDENCE_LABEL: Record<Confidence, string> = {
  low: "Low confidence",
  medium: "Medium confidence",
  high: "High confidence",
};

/** How much a score counts towards the letter: core's `Weight`. */
export type ScoreWeight = "most" | "less" | "least";

/** Core's `Weight::get`: what each weight counts. */
export const SCORE_WEIGHT: Record<ScoreWeight, number> = { most: 4, less: 3, least: 1 };

/** The heading of each group of scores, the heaviest first. */
export const SCORE_WEIGHT_LABEL: Record<ScoreWeight, string> = {
  most: "Counts most",
  less: "Counts a little less",
  least: "Counts least",
};

export interface ScoreName {
  key: keyof Scores;
  name: string;
  high: string;
  weight: ScoreWeight;
}

/** The seven scores, the heaviest first, each with its name, what 10 means and how much it counts. */
export const SCORE_NAMES: ScoreName[] = [
  { key: "fit", name: "Fit to the goal", high: "10 is a complete fit", weight: "most" },
  { key: "longTerm", name: "Long term value", high: "10 is what the project would still choose later", weight: "most" },
  { key: "safety", name: "Consensus and security", high: "10 is the safest", weight: "less" },
  { key: "rules", name: "Agrees with the rules", high: "10 agrees with all of them", weight: "less" },
  { key: "undo", name: "Easy to undo", high: "10 is undone at no cost", weight: "least" },
  { key: "effort", name: "Little work", high: "10 is nothing to do", weight: "least" },
  { key: "speed", name: "Frees the work fast", high: "10 frees it at once", weight: "least" },
];

/** One score as it is shown: its name and its value. */
export interface ShownScore extends ScoreName {
  value: number;
}

/** Scores under one heading. No heading for a grading whose scores all counted the same. */
export interface ScoreGroup {
  weight: ScoreWeight | null;
  scores: ShownScore[];
}

/**
 * The scores of one grade as they are shown. With a long term value: three
 * groups by how much each counts, the heaviest first. A grading from before
 * it has six scores that counted the same, so they come as one group with no
 * heading, in the order they always had.
 */
export function scoreGroups(scores: Scores): ScoreGroup[] {
  const shown = (keys: (keyof Scores)[]): ShownScore[] =>
    keys.flatMap((key) => {
      const name = SCORE_NAMES.find((n) => n.key === key);
      const value = scores[key];
      return name && value !== undefined ? [{ ...name, value }] : [];
    });
  if (scores.longTerm === undefined) {
    return [{ weight: null, scores: shown(["fit", "safety", "undo", "effort", "speed", "rules"]) }];
  }
  return (["most", "less", "least"] as const).map((weight) => ({
    weight,
    scores: shown(SCORE_NAMES.filter((n) => n.weight === weight).map((n) => n.key)),
  }));
}

/** GitHub logins are case-insensitive. */
export function sameLogin(a: string | null | undefined, b: string | null | undefined): boolean {
  return a != null && b != null && a.toLowerCase() === b.toLowerCase();
}

/**
 * True for a decision kept only on this computer: an `L-` id or local
 * visibility. Such a decision is never offered for sharing.
 */
export function isLocal(decision: Pick<Decision, "id" | "visibility">): boolean {
  return decision.id.startsWith("L-") || decision.visibility === "local";
}

export const LOCAL_LABEL = "Only on this Mac";

/**
 * True for a restricted decision: an `S-` id or restricted visibility. The
 * team's service keeps it and shows it to its readers only.
 */
export function isRestricted(decision: Pick<Decision, "id" | "visibility">): boolean {
  return decision.id.startsWith("S-") || decision.visibility === "restricted";
}

export const RESTRICTED_LABEL = "Restricted";

/** Who can read a decision of each type, as the new-decision form offers it. */
export const READERS_TEXT: Record<Visibility, { label: string; hint: string }> = {
  team: { label: "The whole team", hint: "The answer is posted on the issues and pull requests it blocks." },
  restricted: {
    label: "Restricted",
    hint: "Only DCG team members, its decider, whoever files it and any colleague involved. Never commented on GitHub.",
  },
  local: { label: LOCAL_LABEL, hint: "Kept on this computer, never sent to the team's service." },
};

/** The team service's connection, in words. */
export const CONNECTION_LABEL: Record<ConnectionState, string> = {
  connected: "Connected",
  signedOut: "Signed out",
  unreachable: "Cannot be reached",
  notSetUp: "Not set up",
};

/** "the 5.2 release", "Wed 30 Dec 2026". */
export function deferText(until: DeferUntil): string {
  if (until.kind === "event") return until.name.trim();
  const t = Date.parse(until.at);
  if (Number.isNaN(t)) return until.at;
  return new Date(t).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short", year: "numeric" });
}

/** "Needs you", "Deferred until the 5.2 release", "Replaced by D-7". */
export function statusText(status: Status): string {
  switch (status.state) {
    case "deferred":
      return `Deferred until ${deferText(status.until)}`;
    case "replaced":
      return `Replaced by ${status.by}`;
    default:
      return STATUS_LABEL[status.state];
  }
}

/** The mark on a decision an agent closed, on a row and on its page. */
export const CLOSED_BY_AGENT_TAG = "Closed by an agent";

/** Core's `ClosedByAgent::label`, with "you" for the viewer: "Closed by an agent for sam", "Closed by an agent for you". Null when a person closed it. */
export function closedByAgentText(d: Pick<Decision, "decider" | "closedByAgent">, me: string | null = null): string | null {
  if (!d.closedByAgent) return null;
  return `${CLOSED_BY_AGENT_TAG} for ${sameLogin(d.decider, me) ? "you" : d.decider}`;
}

/** Where it came from, as core's `ClosedByAgent::suffix` and the thread: " on decide on Sam's Mac, in thread thr_1". Empty when neither is known. */
export function closedByAgentSource(agent: ClosedByAgent): string {
  return `${agent.computer ? ` on ${agent.computer}` : ""}${agent.thread ? `, in thread ${agent.thread}` : ""}`;
}

/** Core's `RecordedByAgent::label`, with "you" for the viewer: "Recorded by an agent for sam", "Recorded by an agent for you". Null when the decider recorded the answer themselves, or there is none. */
export function recordedByAgentText(d: Pick<Decision, "decider" | "outcome">, me: string | null = null): string | null {
  if (!d.outcome?.recordedByAgent) return null;
  return `Recorded by an agent for ${sameLogin(d.decider, me) ? "you" : d.decider}`;
}

/** Where it came from, as core's `RecordedByAgent::suffix` and the thread: " on decide on Sam's Mac, in thread thr_1". Empty when neither is known. */
export function recordedByAgentSource(agent: RecordedByAgent): string {
  return `${agent.computer ? ` on ${agent.computer}` : ""}${agent.thread ? `, in thread ${agent.thread}` : ""}`;
}

/** Core's `MovedByAgent::label`, with "you" for the viewer: "Moved here by an agent for sam", "Moved here by an agent for you". Null when no agent moved it. */
export function movedByAgentText(d: Pick<Decision, "filedBy" | "movedByAgent">, me: string | null = null): string | null {
  if (!d.movedByAgent) return null;
  return `Moved here by an agent for ${sameLogin(d.filedBy.login, me) ? "you" : d.filedBy.login}`;
}

/** Where it was and what moved it, as core's `MovedByAgent::suffix` and the thread: " on decide on Sam's Mac, in thread thr_1. It was L-3". */
export function movedByAgentSource(agent: MovedByAgent): string {
  return `${agent.computer ? ` on ${agent.computer}` : ""}${agent.thread ? `, in thread ${agent.thread}` : ""}. It was ${agent.from}`;
}

/** The letter the grader gave its own pick, or null when there is no grading. */
export function graderPick(view: DecisionView): { option: string; letter: string | null } | null {
  const grading = view.decision.grading;
  if (!grading) return null;
  const option = grading.report.pick.option;
  return { option, letter: letterOf(view, option) };
}

/** The letter of one option, from the view. null when it is not graded. */
export function letterOf(view: DecisionView, option: string): string | null {
  return view.letters.find((l) => l.option === option)?.letter ?? null;
}

/**
 * Whether the author agrees with the grader, as the Needs me row says it:
 * "Not graded yet", "Grading out of date", "Author agrees", "Author picks A"
 * or "No pick from the author".
 */
export function agreementText(view: DecisionView): string {
  if (view.picks === "notGraded") {
    const author = view.decision.authorPick;
    return author ? `Author picks ${author.option}, not graded` : "No pick, not graded";
  }
  if (view.stale.length > 0) return "Grading out of date";
  switch (view.picks) {
    case "agree":
      return "Author agrees";
    case "disagree":
      return `Author picks ${view.decision.authorPick?.option ?? "another option"}`;
    case "noAuthorPick":
      return "No pick from the author";
  }
}

/** Core's `StaleReason::describe`. */
export function staleText(reason: StaleReason): string {
  switch (reason.reason) {
    case "readAtChanged":
      return "The decision now names other commits than the ones the grading read.";
    case "pullRequestMoved":
      return `Pull request ${reason.repo}#${reason.number} has new commits since the grading.`;
    case "optionNotGraded":
      return `Option ${reason.option} has no grade: it was added after the grading.`;
    case "optionGone":
      return `The grading covers option ${reason.option}, which the decision no longer has.`;
    case "linkedDecisionAnswered":
      return `${reason.decision}, which this one must agree with, was answered after the grading.`;
  }
}

/** The answer of a decider who checked a little and went with the grader's pick: core's `Outcome::trusted_grading`. */
export const TRUSTED_GRADING_LABEL = "Not sure, trusting AI grading";

/**
 * The option an answer that trusts the grading records: the grader's pick,
 * as the decision spells it. null without a grading, and when the decision
 * no longer has the option it picked. Option ids ignore case, as in core.
 */
export function gradedPick(decision: Decision): DecisionOption | null {
  const pick = decision.grading?.report.pick.option;
  if (pick == null) return null;
  return decision.options.find((o) => o.id.toLowerCase() === pick.toLowerCase()) ?? null;
}

/** `B, "Rename it now"` for an option of the decision, or the decider's own words. */
export function answerText(answer: Answer, decision: Decision): string {
  if (answer.kind === "other") return answer.text.trim();
  const option = decision.options.find((o) => o.id === answer.option);
  return option ? `${answer.option}, “${option.title.trim()}”` : answer.option;
}

export function githubUrl(repo: string, number: number, kind: "pull" | "issues"): string {
  return `https://github.com/${repo}/${kind}/${number}`;
}

/** What a link points at, in a few plain words. */
export function linkTargetText(target: LinkTarget): string {
  switch (target.kind) {
    case "pullRequest":
      return `Pull request ${target.repo}#${target.number}`;
    case "issue":
      return `Issue ${target.repo}#${target.number}`;
    case "epic":
      return `${target.release ? "Release epic" : "Epic"} ${target.repo}#${target.number}${target.nextStep ? ", its next step" : ""}`;
    case "thread":
      return `T3 Code thread ${target.thread}, waiting`;
    case "questionCard":
      return `Question card in T3 Code thread ${target.thread}`;
    case "work":
      return target.started
        ? `Work started as thread ${target.started}: ${target.brief.title}`
        : `Work not started yet: ${target.brief.title}`;
    case "decision":
      return `Decision ${target.decision}`;
  }
}

export const DIRECTION_LABEL: Record<Direction, string> = {
  blocks: "Blocks",
  blockedBy: "Waits on",
};

/** One action of a plan, in plain words: which thread gets a message, which work starts, and so on. */
export function actionText(kind: ActionKind): string {
  switch (kind.kind) {
    case "messageThread":
      return `Message the waiting T3 Code thread ${kind.thread} with the answer`;
    case "answerCard":
      return `Answer the question card in thread ${kind.thread}: “${kind.answer}”`;
    case "startThread":
      return `Start a new thread “${kind.brief.title}” in ${kind.brief.t3Project}, from ${kind.brief.baseBranch}, with ${kind.brief.model} at ${kind.brief.effort} effort`;
    case "comment":
      return `Comment the answer on ${kind.repo}#${kind.number}`;
    case "releaseDecision":
      return `Release decision ${kind.target}, which waits on this one`;
  }
}

/** Where a confirmed action stands, in words. */
export type ActionStatus =
  | { tone: "wait"; text: string }
  | { tone: "run"; text: string }
  | { tone: "done"; text: string; link: { label: string; url: string } | null; mono: string | null }
  | { tone: "fail"; text: string };

export const WAITING_FOR_SLOT = "Waiting for a free pull request slot";

export function actionStatus(view: ActionView): ActionStatus {
  const state = view.action.state;
  switch (state.state) {
    case "awaitingConfirmation":
      return { tone: "wait", text: "Waiting for you to confirm" };
    case "planned":
      return view.queuedReason
        ? { tone: "wait", text: `${WAITING_FOR_SLOT}: ${view.queuedReason}` }
        : { tone: "wait", text: "Waiting for a computer" };
    case "claimed":
      return { tone: "run", text: `Running on ${state.claim.computer}` };
    case "failed":
      return { tone: "fail", text: `Failed: ${state.error}` };
    case "done": {
      const result = state.result;
      switch (result.kind) {
        case "threadStarted":
          return { tone: "done", text: "Done: started thread", link: null, mono: result.thread };
        case "commented":
          return {
            tone: "done",
            text: "Done: comment posted",
            link: result.url ? { label: "Open the comment", url: result.url } : null,
            mono: null,
          };
        case "sent":
          return { tone: "done", text: "Done: message sent", link: null, mono: null };
        case "answered":
          return { tone: "done", text: "Done: card answered", link: null, mono: null };
        case "released":
          return { tone: "done", text: "Done: decision released", link: null, mono: null };
      }
    }
  }
}

/** "Due in 5 d", "Due today", "Overdue by 2 d". */
export function dueText(dueAt: string | null, now: number): string | null {
  if (!dueAt) return null;
  const t = Date.parse(dueAt);
  if (Number.isNaN(t)) return null;
  const days = Math.round((t - now) / 86_400_000);
  if (days > 0) return `Due in ${days} d`;
  if (days === 0) return "Due today";
  return `Overdue by ${-days} d`;
}

/** "Filed 3 d ago". */
export function ageText(createdAt: string, now: number): string {
  const ago = relativeAgo(createdAt, now);
  return ago ? `Filed ${ago}` : "Filed";
}

/** "1 decision", "3 decisions". */
export function countText(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}
