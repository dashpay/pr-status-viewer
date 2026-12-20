// The words of "What's left?": the state of a run, the next step of a line
// that is left, the status line while a run waits or runs, and the one
// line about an answer. Core's own labels are copied here, and a test reads
// core's files and fails when they differ. Only `WhatsLeft.tsx` (a chunk of
// its own) imports this file.

import { clockTime, relativeAgo } from "../../lib/format";
import type { AnswerRef, NextAction, RoadmapRunView, RunKind, RunScope, RunStateKind } from "../types";
import { githubUrl } from "./text";

/** Core's `RunKind::label`: the heading of its section. */
export const RUN_KIND_LABEL: Record<RunKind, string> = {
  whatsLeft: "What's left",
  qa: "QA",
};

/** Core's `RunStateKind::label`: the pill beside a run. */
export const RUN_STATE_LABEL: Record<RunStateKind, string> = {
  asked: "Waiting",
  running: "Running",
  done: "Answered",
  failed: "Failed",
  stopped: "Stopped",
};

/** Core's `NextAction::label`: the pill beside a line that is left. */
export const NEXT_ACTION_LABEL: Record<NextAction, string> = {
  build: "Build",
  review: "Review",
  merge: "Merge",
  decide: "Decide",
  answer: "Answer",
  test: "Test",
  other: "Other",
};

/** The button that asks, before there is any answer. */
export const ASK_WHATS_LEFT = "What's left?";
/** The button that asks once there is an answer, or after a run failed or was stopped. */
export const ASK_AGAIN = "Ask again";

/** The one line where runs cannot be read because the team's service does not answer. */
export const WHATS_LEFT_NEEDS_SERVICE = "“What's left?” needs the team's decisions service, which is not connected.";

/** What a run is about, in words: "R-3" or "the category PQAI". */
export function scopeWords(scope: RunScope, title: string): string {
  if (scope.kind === "everything") return "every open epic";
  return scope.kind === "epic" ? scope.epic : `the category ${title}`;
}

/** The status line of a run that waits or runs, and of one that ended without an answer. */
export function runStatusLine(run: RoadmapRunView, now: number): string {
  switch (run.state.state) {
    case "asked":
      return `Waiting for ${run.runBy}'s computer…`;
    case "running": {
      const since = clockTime(run.startedAt) ?? relativeAgo(run.startedAt, now);
      return `Running on ${run.computer ?? "a computer"}${since ? ` since ${since}` : ""}…`;
    }
    case "failed":
      return run.state.error;
    case "stopped":
      return `Stopped by ${run.state.by}.`;
    case "done":
      return "Answered.";
  }
}

/** The short form of a commit id. */
export function shortSha(sha: string): string {
  return sha.slice(0, 7);
}

/** The one line under an answer: who asked, when it answered, the computer and the commits. */
export function answeredLine(run: RoadmapRunView, commits: { repo: string; sha: string }[], now: number): string {
  const parts = [`Asked by ${run.askedBy}`];
  const when = relativeAgo(run.endedAt, now);
  parts.push(when ? `answered ${when}` : "answered");
  if (run.computer) parts.push(`on ${run.computer}`);
  if (commits.length > 0) parts.push(`read at ${commits.map((c) => `${c.repo}@${shortSha(c.sha)}`).join(", ")}`);
  return parts.join(" · ");
}

/** A reference as it is shown: `owner/name#123`, or an id. */
export function refText(ref: AnswerRef): string {
  switch (ref.kind) {
    case "issue":
    case "pullRequest":
    case "github":
      return `${ref.repo}#${ref.number}`;
    case "decision":
      return ref.decision;
    case "question":
      return ref.question;
    case "expectation":
      return ref.expectation;
  }
}

/** Where a reference on GitHub opens; null for a decision, a question or an expectation, which open in the app. GitHub takes an issue address to the pull request when it is one. */
export function refUrl(ref: AnswerRef): string | null {
  if (ref.kind === "pullRequest") return githubUrl(ref.repo, ref.number, "pull");
  if (ref.kind === "issue" || ref.kind === "github") return githubUrl(ref.repo, ref.number, "issues");
  return null;
}

/** The words a screen reader says for a reference. */
export function refLabel(ref: AnswerRef): string {
  switch (ref.kind) {
    case "issue":
      return `Issue ${refText(ref)}`;
    case "pullRequest":
      return `Pull request ${refText(ref)}`;
    case "github":
      return `${refText(ref)} on GitHub`;
    case "decision":
      return `Decision ${ref.decision}`;
    case "question":
      return `Question ${ref.question}`;
    case "expectation":
      return `Expectation ${ref.expectation}`;
  }
}
