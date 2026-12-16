// Decisions in the pull request lists. A pull request that an open decision
// blocks carries a "Decision" tag linking to it; when that decision is the
// viewer's to take now, the pull request also counts under the pull request
// views' "Needs me", with the next step "Your move: decide".
//
// Two pure steps, both no-ops without decisions: `prDecisionIndex` reads the
// open decisions (in the backend's order) once, and `applyPrDecisions` puts
// the viewer's into a snapshot. The app store keeps the backend's snapshot
// and shows the one this returns.

import type { NextStep, PullRequest, Snapshot } from "../../types";
import type { DecisionId, DecisionView, Level, Login } from "../types";
import { isOpen, sameLogin } from "./text";

/** One open decision in a pull request's way. */
export interface PrDecisionMark {
  id: DecisionId;
  question: string;
  level: Level;
  /** The viewer is its decider and it waits for them now. */
  mine: boolean;
}

export interface PrDecisions {
  /** Changes whenever anything shown changes, so a caller can skip equal updates. */
  key: string;
  /** By `prKey`: the decisions in the backend's order. */
  byPr: Readonly<Record<string, readonly PrDecisionMark[]>>;
}

export const NO_PR_DECISIONS: PrDecisions = { key: "", byPr: {} };

/** The next step's stage for a pull request that waits on the viewer's decision. */
export const DECISION_STAGE = "decision";
export const DECIDE_STEP = "Your move: decide";

/** Repositories compare without regard to letter case, as on GitHub. */
export function prKey(repo: string, number: number): string {
  return `${repo.toLowerCase()}#${number}`;
}

/**
 * For every pull request an open decision blocks (a `blocks` link to it), the
 * decisions in its way, in the order given. A decision is the viewer's when
 * they are its decider and its status is "needs you".
 */
export function prDecisionIndex(open: readonly DecisionView[], viewer: Login | null): PrDecisions {
  const byPr: Record<string, PrDecisionMark[]> = {};
  for (const view of open) {
    const d = view.decision;
    if (!isOpen(d.status)) continue;
    const mine = d.status.state === "needsYou" && sameLogin(d.decider, viewer);
    for (const link of d.links) {
      if (link.direction !== "blocks" || link.target.kind !== "pullRequest") continue;
      const key = prKey(link.target.repo, link.target.number);
      const marks = (byPr[key] ??= []);
      if (marks.some((m) => m.id === d.id)) continue;
      marks.push({ id: d.id, question: d.question, level: view.level, mine });
    }
  }
  const entries = Object.entries(byPr);
  if (entries.length === 0) return NO_PR_DECISIONS;
  const key = entries
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([pr, marks]) => `${pr}=${marks.map((m) => `${m.id}:${m.mine ? 1 : 0}:${m.level}:${m.question}`).join(",")}`)
    .join(";");
  return { key, byPr };
}

/** The decisions in this pull request's way, or an empty list. */
export function marksFor(index: PrDecisions, pr: Pick<PullRequest, "repo" | "number">): readonly PrDecisionMark[] {
  return index.byPr[prKey(pr.repo, pr.number)] ?? NONE;
}

const NONE: readonly PrDecisionMark[] = [];

/**
 * The snapshot with the viewer's decisions put in: each pull request that
 * waits on a decision of theirs needs them, and its next step says so. The
 * same snapshot comes back when nothing changes.
 */
export function applyPrDecisions(snapshot: Snapshot, index: PrDecisions): Snapshot {
  if (index === NO_PR_DECISIONS || Object.keys(index.byPr).length === 0) return snapshot;
  let changed = false;
  const projects = snapshot.projects.map((project) => {
    let projectChanged = false;
    const prs = project.prs.map((pr) => {
      const mine = marksFor(index, pr).find((m) => m.mine);
      if (!mine) return pr;
      projectChanged = true;
      const nextStep: NextStep = {
        stage: DECISION_STAGE,
        label: DECIDE_STEP,
        detail: `${mine.id}: ${mine.question}`,
        actor: "author",
      };
      return { ...pr, needsMe: true, needsMeReason: pr.needsMe ? pr.needsMeReason : DECIDE_STEP, nextStep };
    });
    if (!projectChanged) return project;
    changed = true;
    return { ...project, prs };
  });
  return changed ? { ...snapshot, projects } : snapshot;
}

/** "Decision", or "2 decisions" when several stand in the way. */
export function tagLabel(marks: readonly PrDecisionMark[]): string {
  return marks.length === 1 ? "Decision" : `${marks.length} decisions`;
}

/** The tag's tooltip: each decision with its id and question. */
export function tagTitle(marks: readonly PrDecisionMark[]): string {
  const lines = marks.map((m) => `${m.id}: ${m.question}${m.mine ? " (yours)" : ""}`);
  return `Waits on ${marks.length === 1 ? "a decision" : `${marks.length} decisions`}. ${lines.join(" · ")}`;
}
