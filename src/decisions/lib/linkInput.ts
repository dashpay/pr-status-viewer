// Reading what a person types for a link: `owner/name#123` or a github.com
// link for a pull request, issue or epic, a T3 Code thread's id, or another
// decision's id. Only the shape is checked here; the backend checks the rest
// and says what is wrong next to the field.

import type { LinkTarget } from "../types";

export type LinkKind = "pullRequest" | "issue" | "epic" | "thread" | "decision";

export const LINK_KIND_LABEL: Record<LinkKind, string> = {
  pullRequest: "Pull request",
  issue: "Issue",
  epic: "Epic",
  thread: "T3 Code thread",
  decision: "Another decision",
};

export const LINK_KIND_HINT: Record<LinkKind, string> = {
  pullRequest: "owner/name#123 or a pull request link",
  issue: "owner/name#123 or an issue link",
  epic: "owner/name#123 or the epic's issue link",
  thread: "The thread's id, as T3 Code shows it",
  decision: "Its id, such as D-12",
};

export interface EpicFlags {
  release: boolean;
  nextStep: boolean;
}

const URL_RE = /^(?:https?:\/\/)?(?:www\.)?github\.com\/([A-Za-z0-9-]{1,39})\/([A-Za-z0-9._-]{1,100})\/(pull|issues)\/(\d+)(?:[/?#].*)?$/i;
const SHORT_RE = /^([A-Za-z0-9-]{1,39})\/([A-Za-z0-9._-]{1,100})#(\d+)$/;

/**
 * The link target the text names, or a sentence saying what is wrong. A
 * github.com link says by itself whether it is a pull request or an issue,
 * and wins over the kind chosen (an epic stays an epic).
 */
export function parseLinkInput(kind: LinkKind, text: string, epic: EpicFlags = { release: false, nextStep: false }): LinkTarget | string {
  const value = text.trim();
  if (!value) return `Enter what to link: ${LINK_KIND_HINT[kind].charAt(0).toLowerCase()}${LINK_KIND_HINT[kind].slice(1)}.`;
  if (kind === "thread") {
    return /^[^\s/]{1,200}$/.test(value) ? { kind: "thread", thread: value } : "A thread id has no spaces or slashes.";
  }
  if (kind === "decision") {
    const id = value.toUpperCase();
    return /^[DSL]-[1-9][0-9]*$/.test(id) ? { kind: "decision", decision: id } : "A decision id looks like D-12.";
  }
  const url = URL_RE.exec(value);
  const short = SHORT_RE.exec(value);
  if (!url && !short) return "Use owner/name#123 or a github.com link.";
  const repo = url ? `${url[1]}/${url[2]}` : `${short![1]}/${short![2]}`;
  const number = Number(url ? url[4] : short![3]);
  if (!Number.isSafeInteger(number) || number < 1) return "Numbers start at 1.";
  if (kind === "epic") return { kind: "epic", repo, number, release: epic.release, nextStep: epic.nextStep };
  const isPull = url ? url[3].toLowerCase() === "pull" : kind === "pullRequest";
  return isPull ? { kind: "pullRequest", repo, number, observed: null } : { kind: "issue", repo, number };
}
