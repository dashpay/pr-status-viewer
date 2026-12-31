// The mock backend's stand-in for core's rules (decisions-core): the view of
// a decision, the order of Needs me, the plan an answer runs and its summary.
// Only the mock uses this; the UI shows what the backend's views say and
// never works any of it out itself. Kept close to core, not exact.

import type {
  Action,
  ActionKind,
  Answer,
  Decision,
  DecisionView,
  Frees,
  GraderTier,
  GradingDepth,
  GradingEffort,
  Letter,
  Level,
  Login,
  PickAgreement,
  PlannedAction,
  Scores,
  StaleReason,
  Status,
  StatusKind,
} from "../types";
import { SCORE_WEIGHT } from "../lib/text";
import { togetherView } from "./togetherEngine";

const ALL_STATUSES: StatusKind[] = [
  "draft",
  "grading",
  "needsYou",
  "decided",
  "carriedOut",
  "done",
  "deferred",
  "withdrawn",
  "replaced",
  "notADecision",
];

const OPEN: StatusKind[] = ["draft", "grading", "needsYou", "deferred"];
const FINAL: StatusKind[] = ["withdrawn", "replaced", "notADecision"];

export function isOpenStatus(status: Status): boolean {
  return OPEN.includes(status.state);
}

/**
 * Core's `Scores::letter`: the mean of the seven scores, each counted by its
 * weight, against 8.5, 7.0, 5.5 and 4.0, then the cap for risk. A grading from
 * before the long term value keeps the plain mean of its six scores.
 */
export function letterFor(scores: Scores): Letter {
  const { fit, longTerm, safety, undo, effort, speed, rules } = scores;
  const [total, weights] =
    longTerm === undefined
      ? [fit + safety + undo + effort + speed + rules, 6]
      : [
          SCORE_WEIGHT.most * (fit + longTerm) + SCORE_WEIGHT.less * (safety + rules) + SCORE_WEIGHT.least * (undo + effort + speed),
          2 * SCORE_WEIGHT.most + 2 * SCORE_WEIGHT.less + 3 * SCORE_WEIGHT.least,
        ];
  const atLeast = (tenths: number) => total * 10 >= tenths * weights;
  const byMean: Letter = atLeast(85) ? "A" : atLeast(70) ? "B" : atLeast(55) ? "C" : atLeast(40) ? "D" : "F";
  const low = Math.min(safety, rules);
  const cap: Letter = low <= 3 ? "D" : low <= 5 ? "C" : "A";
  const order: Letter[] = ["A", "B", "C", "D", "F"];
  return order[Math.max(order.indexOf(byMean), order.indexOf(cap))];
}

/**
 * Core's `needed_grading`: which grader grades a decision, and how hard it
 * works. Trivial and simple go to the standard model whatever the level;
 * otherwise Low and Medium go to the standard model at xhigh, High to the top
 * model (xhigh when it cannot be undone) and Critical to the top model at xhigh.
 */
export function neededGrading(
  cannotBeUndone: boolean,
  level: Level,
  depth: GradingDepth,
): { grader: GraderTier; effort: GradingEffort } {
  if (depth === "trivial") return { grader: "standard", effort: "medium" };
  if (depth === "simple") return { grader: "standard", effort: "high" };
  switch (level) {
    case "low":
    case "medium":
      return { grader: "standard", effort: "xhigh" };
    case "high":
      return { grader: "top", effort: cannotBeUndone ? "xhigh" : "high" };
    case "critical":
      return { grader: "top", effort: "xhigh" };
  }
}

/** Core's `in_table`. */
function inTable(from: Status, to: StatusKind): boolean {
  const f = from.state;
  if (
    (f === "draft" && to === "grading") ||
    (f === "grading" && to === "needsYou") ||
    (f === "needsYou" && (to === "grading" || to === "decided")) ||
    (f === "decided" && to === "carriedOut") ||
    (f === "carriedOut" && to === "done")
  ) {
    return true;
  }
  if (OPEN.includes(f) && (to === "deferred" || to === "withdrawn" || to === "notADecision")) return true;
  if (from.state === "deferred") return to === from.returnTo || (to === "grading" && from.returnTo !== "draft");
  return false;
}

/** Core's `next_statuses`. */
export function nextStatuses(from: Status): StatusKind[] {
  if (FINAL.includes(from.state)) return [];
  return ALL_STATUSES.filter((to) => to === "replaced" || inTable(from, to));
}

function waitingOn(id: string, all: Decision[]): Decision[] {
  const found = new Set<string>();
  for (const d of all) {
    for (const link of d.links) {
      if (link.target.kind !== "decision") continue;
      if (link.direction === "blocks" && d.id === id) found.add(link.target.decision);
      if (link.direction === "blockedBy" && link.target.decision === id) found.add(d.id);
    }
  }
  found.delete(id);
  return all.filter((d) => found.has(d.id) && isOpenStatus(d.status));
}

/** Core's `Register::frees`, without the release and next-step flags' finer points. */
export function freesFor(decision: Decision, all: Decision[]): Frees {
  const frees: Frees = {
    pullRequests: 0,
    threads: 0,
    questionCards: 0,
    workToStart: 0,
    issues: 0,
    epics: 0,
    releaseEpics: 0,
    epicNextSteps: 0,
    decisions: 0,
  };
  if (!isOpenStatus(decision.status)) return frees;
  const seenTargets = new Set<string>();
  const seenDecisions = new Set<string>([decision.id]);
  const stack = [decision];
  while (stack.length) {
    const d = stack.pop()!;
    for (const link of d.links) {
      if (link.direction !== "blocks") continue;
      const t = link.target;
      let key: string;
      switch (t.kind) {
        case "decision":
          continue;
        case "work":
          if (t.started) continue;
          key = `work:${d.id}:${link.id}`;
          break;
        case "pullRequest":
          if (t.observed && t.observed.state !== "open") continue;
          key = `pr:${t.repo.toLowerCase()}#${t.number}`;
          break;
        case "issue":
          key = `issue:${t.repo.toLowerCase()}#${t.number}`;
          break;
        case "epic":
          key = `epic:${t.repo.toLowerCase()}#${t.number}`;
          break;
        case "thread":
          key = `thread:${t.thread}`;
          break;
        case "questionCard":
          key = `card:${t.thread}:${t.card}`;
          break;
      }
      if (seenTargets.has(key)) continue;
      seenTargets.add(key);
      if (t.kind === "pullRequest") frees.pullRequests++;
      else if (t.kind === "issue") frees.issues++;
      else if (t.kind === "epic") {
        frees.epics++;
        if (t.release) frees.releaseEpics++;
        if (t.nextStep) frees.epicNextSteps++;
      } else if (t.kind === "thread") frees.threads++;
      else if (t.kind === "questionCard") frees.questionCards++;
      else if (t.kind === "work") frees.workToStart++;
    }
    for (const next of waitingOn(d.id, all)) {
      if (seenDecisions.has(next.id)) continue;
      seenDecisions.add(next.id);
      frees.decisions++;
      stack.push(next);
    }
  }
  return frees;
}

function workItems(f: Frees): number {
  return f.pullRequests + f.threads + f.questionCards + f.workToStart + f.issues + f.epics;
}

/** Core's `Frees::sentence`. */
export function freesSentence(f: Frees): string {
  const parts = (
    [
      [f.pullRequests, "pull request", "pull requests"],
      [f.threads, "thread", "threads"],
      [f.questionCards, "question card", "question cards"],
      [f.workToStart, "new thread", "new threads"],
      [f.issues, "issue", "issues"],
      [f.epics, "epic", "epics"],
      [f.decisions, "decision", "decisions"],
    ] as [number, string, string][]
  )
    .filter(([n]) => n > 0)
    .map(([n, one, many]) => `${n} ${n === 1 ? one : many}`);
  return parts.length ? `Frees: ${parts.join(", ")}` : "Frees nothing right now";
}

/** Core's `level_for`. */
export function levelFor(f: Frees, dueAt: string | null, now: number): Level {
  const waiting = f.pullRequests + f.threads + f.questionCards + f.workToStart;
  const dueSoon = dueAt != null && Date.parse(dueAt) <= now + 7 * 86_400_000;
  if (f.releaseEpics > 0 || waiting >= 5 || dueSoon) return "critical";
  if (waiting >= 2 || f.epicNextSteps > 0) return "high";
  if (workItems(f) >= 1) return "medium";
  return "low";
}

function pickAgreement(d: Decision): PickAgreement {
  if (!d.grading) return "notGraded";
  if (!d.authorPick) return "noAuthorPick";
  return d.grading.report.pick.option === d.authorPick.option ? "agree" : "disagree";
}

/** Core's `Grading::stale_reasons`. */
function staleReasons(d: Decision): StaleReason[] {
  const g = d.grading;
  if (!g) return [];
  const reasons: StaleReason[] = [];
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const sameList = d.readAt.every((r) => g.readAt.some((x) => same(x, r))) && g.readAt.every((r) => d.readAt.some((x) => same(x, r)));
  if (!sameList) reasons.push({ reason: "readAtChanged" });
  for (const r of g.readAt) {
    if (r.kind !== "pullRequest") continue;
    for (const link of d.links) {
      const t = link.target;
      if (t.kind !== "pullRequest" || t.repo !== r.repo || t.number !== r.number || !t.observed?.head) continue;
      if (!t.observed.head.startsWith(r.head) && !r.head.startsWith(t.observed.head)) {
        reasons.push({ reason: "pullRequestMoved", repo: r.repo, number: r.number, head: t.observed.head });
      }
    }
  }
  for (const o of d.options) {
    if (!g.report.grades.some((x) => x.option === o.id)) reasons.push({ reason: "optionNotGraded", option: o.id });
  }
  for (const x of g.report.grades) {
    if (!d.options.some((o) => o.id === x.option)) reasons.push({ reason: "optionGone", option: x.option });
  }
  return reasons;
}

/** Core's `Grading::linked_answers_since`, as `DecisionView::of` adds it: the decisions it must agree with that were answered after its grading. */
function linkedAnswersSince(d: Decision, all: Decision[]): StaleReason[] {
  const g = d.grading;
  if (!g) return [];
  const linked = all.filter((o) => o.id !== d.id && (d.linkedDecisions.includes(o.id) || o.linkedDecisions.includes(d.id)));
  return linked
    .filter((o) => o.outcome != null && Date.parse(o.outcome.decidedAt) > Date.parse(g.gradedAt))
    .map((o) => ({ reason: "linkedDecisionAnswered" as const, decision: o.id }));
}

/** Core's `DecisionView::of`. */
export function viewOf(decision: Decision, all: Decision[], now: number): DecisionView {
  const frees = freesFor(decision, all);
  const computedLevel = isOpenStatus(decision.status) ? levelFor(frees, decision.dueAt, now) : "low";
  const stale = [...staleReasons(decision), ...linkedAnswersSince(decision, all)];
  const together = togetherView(decision, stale);
  return {
    decision,
    level: decision.importance.overridden?.level ?? computedLevel,
    computedLevel,
    frees,
    freesText: freesSentence(frees),
    letters: (decision.grading?.report.grades ?? []).map((g) => ({ option: g.option, letter: letterFor(g.scores) })),
    picks: pickAgreement(decision),
    stale,
    nextStatuses: nextStatuses(decision.status),
    ...(together ? { together } : {}),
  };
}

const RANK: Record<Level, number> = { critical: 3, high: 2, medium: 1, low: 0 };

/** The number after `D-` or `L-`. */
function decisionNumber(id: string): number {
  return Number(id.slice(2)) || 0;
}

/**
 * Core's `compare_ranked`: the team's decisions (`D-`), then the restricted
 * ones (`S-`), then the local ones (`L-`), and within each the higher level,
 * then the lower number.
 */
export function compareViews(a: DecisionView, b: DecisionView): number {
  const place = (view: DecisionView) => "DSL".indexOf(view.decision.id[0]);
  return (
    place(a) - place(b) ||
    RANK[b.level] - RANK[a.level] ||
    decisionNumber(a.decision.id) - decisionNumber(b.decision.id) ||
    a.decision.id.localeCompare(b.decision.id)
  );
}

/** Core's `ListOrder::Frees`: what frees the most work first, then as `compareViews`. */
export function freesMost(a: DecisionView, b: DecisionView): number {
  return workItems(b.frees) - workItems(a.frees) || compareViews(a, b);
}

export function describe(answer: Answer, d: Decision): string {
  if (answer.kind === "other") return answer.text.trim();
  const option = d.options.find((o) => o.id === answer.option);
  return option ? `option ${answer.option}, "${option.title.trim()}"` : `option ${answer.option}`;
}

/** Core's `plan_actions`, simplified. */
export function planFor(d: Decision, answer: Answer, note: string | null, all: Decision[]): PlannedAction[] {
  const chosen = answer.kind === "option" ? answer.option : null;
  const mayComment = d.visibility === "team" && d.id.startsWith("D-");
  const actions: PlannedAction[] = [];
  const releases: string[] = [];
  const push = (kind: ActionKind, runBy: Login) => {
    if (!actions.some((a) => JSON.stringify(a.kind) === JSON.stringify(kind))) actions.push({ kind, runBy });
  };
  for (const link of d.links) {
    if (link.direction !== "blocks") continue;
    const effect = link.onChoice.find((e) => e.option === chosen)?.effect ?? null;
    if (effect?.do === "skip") continue;
    const text = effect?.do === "run" && effect.text?.trim() ? effect.text : null;
    const t = link.target;
    switch (t.kind) {
      case "thread":
        push(
          {
            kind: "messageThread",
            thread: t.thread,
            text: [
              `Decision ${d.id} has been answered by ${d.decider}.`,
              "",
              `Question: ${d.question}`,
              `Answer: ${describe(answer, d)}`,
              ...(note ? [`Note: ${note}`] : []),
              ...(text ? [`For this thread: ${text}`] : []),
            ].join("\n"),
          },
          link.addedBy,
        );
        break;
      case "questionCard":
        push({ kind: "answerCard", thread: t.thread, card: t.card, answer: text ?? describe(answer, d) }, link.addedBy);
        break;
      case "work":
        if (!t.started && effect?.do === "run") push({ kind: "startThread", link: link.id, brief: t.brief }, link.addedBy);
        break;
      case "pullRequest":
      case "issue":
      case "epic":
        if (mayComment) {
          push(
            {
              kind: "comment",
              repo: t.repo,
              number: t.number,
              body: `Decision ${d.id} has been answered.\n\nQuestion: ${d.question}\nAnswer: ${describe(answer, d)}`,
            },
            d.decider,
          );
        }
        break;
      case "decision": {
        const other = all.find((x) => x.id === t.decision);
        if ((!other || isOpenStatus(other.status)) && !releases.includes(t.decision)) releases.push(t.decision);
      }
    }
  }
  for (const other of waitingOn(d.id, all)) if (!releases.includes(other.id)) releases.push(other.id);
  for (const target of releases) push({ kind: "releaseDecision", target }, d.decider);
  return actions;
}

/** Core's `ActionPlan::summary`. */
export function planSummary(actions: { kind: ActionKind }[], answer: Answer): string {
  const lead = answer.kind === "option" ? `Choosing ${answer.option}` : "Your answer";
  const count = (k: ActionKind["kind"]) => actions.filter((a) => a.kind.kind === k).length;
  const parts = (
    [
      [count("messageThread"), "messages", "thread", "threads"],
      [count("answerCard"), "answers", "question card", "question cards"],
      [count("startThread"), "starts", "new thread", "new threads"],
      [count("comment"), "posts", "comment", "comments"],
      [count("releaseDecision"), "releases", "decision", "decisions"],
    ] as [number, string, string, string][]
  )
    .filter(([n]) => n > 0)
    .map(([n, verb, one, many]) => `${verb} ${n} ${n === 1 ? one : many}`);
  if (parts.length === 0) return `${lead} runs nothing.`;
  if (parts.length === 1) return `${lead} ${parts[0]}.`;
  return `${lead} ${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}.`;
}

/** The stored actions an answer creates: each awaits confirmation. */
export function actionsFrom(planned: PlannedAction[], decision: string, nextId: () => string, at: string): Action[] {
  return planned.map((p) => ({
    id: nextId(),
    decision,
    kind: p.kind,
    runBy: p.runBy,
    state: { state: "awaitingConfirmation" },
    attempts: 0,
    createdAt: at,
    updatedAt: at,
  }));
}
