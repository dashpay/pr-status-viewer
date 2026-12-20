// Where a pull request merges: into its repository's default branch (for
// dashpay/platform, v5.2-dev), or into some other branch, such as the PR it
// is stacked on, a feature branch or a release branch. The list shows the
// second kind quieter, and says "into <branch>" on its second line, so the
// dimming is never the only signal.

import type { PullRequest } from "../types";

/**
 * The branch the PR merges into when that is not its repository's default
 * branch, e.g. "feat/random-token-amounts". Null when it merges into the
 * default branch, or when either branch is not known (an older snapshot,
 * or GitHub did not say).
 */
export function offDefaultBase(pr: Pick<PullRequest, "baseBranch" | "defaultBranch">): string | null {
  const base = pr.baseBranch;
  const fallback = pr.defaultBranch;
  if (!base || !fallback) return null;
  return base === fallback ? null : base;
}

/** "into feat/random-token-amounts", for the row's second line. */
export function intoText(branch: string): string {
  return `into ${branch}`;
}

/** What the detail says about the base: "feat/x, not the default branch (v5.2-dev)". */
export function mergesIntoText(pr: Pick<PullRequest, "baseBranch" | "defaultBranch">): string {
  if (!pr.defaultBranch) return pr.baseBranch;
  if (offDefaultBase(pr) == null) return `${pr.baseBranch}, the default branch`;
  return `${pr.baseBranch}, not the default branch (${pr.defaultBranch})`;
}
