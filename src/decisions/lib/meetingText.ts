// Words for meetings: core's own labels (`MeetingSource::label`,
// `DraftKind::label`, `MeetingDraftState::label`) and plain sentences for what
// the backend sends. Pure. Nothing here decides a rule: whether a proposal can
// be filed as it stands is the backend's answer, and how many drafts wait and
// when they expire come from its view.

import type {
  DraftKind,
  DraftProposal,
  GoogleMeetState,
  MeetingDraftState,
  MeetingQueueState,
  MeetingSource,
  NewParty,
  RecordRef,
} from "../types";
import { sameLogin } from "./text";

/** Core's `MeetingSource::label`. */
export const MEETING_SOURCE_LABEL: Record<MeetingSource, string> = {
  pasted: "Pasted",
  transcript: "Transcript from Google Meet",
  notes: "Notes from Google Meet",
  transcriptAndNotes: "Transcript and notes from Google Meet",
};

/** Core's `DraftKind::label`: the words on a draft's pill. */
export const DRAFT_KIND_LABEL: Record<DraftKind, string> = {
  decision: "Decision",
  expectation: "Expectation",
  question: "Question",
};

/** Core's `MeetingDraftState::label`. */
export const MEETING_DRAFT_STATE_LABEL: Record<MeetingDraftState["state"], string> = {
  new: "New",
  confirmed: "Confirmed",
  discarded: "Discarded",
  expired: "Expired",
};

/** Where a meeting on this computer stands, in words. */
export const MEETING_QUEUE_STATE_LABEL: Record<MeetingQueueState, string> = {
  waiting: "Waiting to be drafted",
  drafting: "Being drafted",
  failed: "Drafting failed",
};

/** How reading Google Meet goes, in words. */
export const GOOGLE_STATE_LABEL: Record<GoogleMeetState, string> = {
  notAvailable: "Not available in this build",
  signedOut: "Signed out",
  signedIn: "Signed in",
  unavailable: "Cannot be reached",
};

/** The most characters of meeting text the app takes (core's `MAX_MEETING_TEXT_CHARS`). */
export const MAX_MEETING_TEXT_CHARS = 200_000;

/** "3 drafts waiting", "1 draft waiting", "Nothing waiting". */
export function waitingText(n: number): string {
  if (n <= 0) return "Nothing waiting";
  return `${n} ${n === 1 ? "draft" : "drafts"} waiting`;
}

/** When the waiting drafts expire, in words: "Expire in 12 days", "Expire in 5 hours", "Expire within the hour". */
export function expiresText(expiresAt: string, now: number): string {
  const left = Date.parse(expiresAt) - now;
  if (Number.isNaN(left)) return "";
  if (left <= 0) return "Expire now";
  const days = Math.floor(left / 86_400_000);
  if (days >= 1) return `Expire in ${days} ${days === 1 ? "day" : "days"}`;
  const hours = Math.floor(left / 3_600_000);
  if (hours >= 1) return `Expire in ${hours} ${hours === 1 ? "hour" : "hours"}`;
  return "Expire within the hour";
}

/** Whom a party names, the viewer as "you": `bruno`, `you`, `the mobile team`. */
export function newPartyText(party: NewParty, me: string | null): string {
  if (party.kind === "team") return `the ${party.team} team`;
  return sameLogin(party.login, me) ? "you" : party.login;
}

/**
 * Who a proposal names, as the register knows them, or the name the meeting
 * used when the register knows nobody by it: "bruno", "Not matched: the
 * mobile people", "Nobody named".
 */
export function whoText(proposal: Pick<DraftProposal, "who" | "whoNamed">, me: string | null): string {
  if (proposal.who) return newPartyText(proposal.who, me);
  return proposal.whoNamed.trim() ? `Not matched: ${proposal.whoNamed.trim()}` : "Nobody named";
}

/** What "who" means for each kind, as the label beside it. */
export const WHO_LABEL: Record<DraftKind, string> = {
  decision: "Decider",
  expectation: "Of whom",
  question: "Asked of",
};

/** What "by when" means for each kind. */
export const DUE_LABEL: Record<DraftKind, string> = {
  decision: "Answer needed by",
  expectation: "By",
  question: "By",
};

/** What the options are for each kind. */
export const OPTIONS_LABEL: Record<DraftKind, string> = {
  decision: "Options",
  expectation: "Options",
  question: "Answers to pick",
};

/** The button that confirms a draft: a decision always needs its options written out first. */
export function confirmLabel(kind: DraftKind): string {
  return kind === "decision" ? "Complete and confirm" : "Confirm";
}

/**
 * Who the record is filed as, said plainly: confirming files it as the
 * viewer. "You expect this of bruno", "You ask petra", "You file this decision
 * for the team, and bruno decides it".
 */
export function filedAsText(kind: DraftKind, who: NewParty | null, me: string | null): string {
  switch (kind) {
    case "expectation":
      return who ? `You expect this of ${newPartyText(who, me)}.` : "You expect this of whoever you name.";
    case "question":
      return who ? `You ask ${newPartyText(who, me)}.` : "You ask whoever you name.";
    case "decision":
      if (!who) return "You file this decision for the team.";
      return who.kind === "person" && sameLogin(who.login, me)
        ? "You file this decision for the team, and you decide it."
        : `You file this decision for the team, and ${newPartyText(who, me)} decides it.`;
  }
}

/** "Confirmed as E-7", "Discarded", "Expired": a settled draft, with no content. */
export function settledText(state: Exclude<MeetingDraftState, { state: "new" }>): string {
  return state.state === "confirmed" ? `Confirmed as ${state.record.id}` : MEETING_DRAFT_STATE_LABEL[state.state];
}

/** The kind of record a reference names, in words: "expectation E-7". */
export function recordText(record: RecordRef): string {
  return `${record.kind} ${record.id}`;
}

/** "1,234 of 200,000 characters". */
export function charCountText(n: number, max = MAX_MEETING_TEXT_CHARS): string {
  return `${n.toLocaleString("en-US")} of ${max.toLocaleString("en-US")} characters`;
}

/** The length of a text as core counts it: in characters, not UTF-16 units. */
export function charCount(text: string): number {
  // A character outside the basic plane is two UTF-16 units, and one character.
  return text.length - (text.match(/[\uD800-\uDBFF][\uDC00-\uDFFF]/g)?.length ?? 0);
}

const MEET_CODE = /^[a-z]{3}-[a-z]{4}-[a-z]{3}$/;

/**
 * The meeting code in what the person typed: a code (`abc-mnop-xyz`) or a
 * Meet link (`https://meet.google.com/abc-mnop-xyz?authuser=0`). null when it
 * is neither.
 */
export function meetingCodeFrom(input: string): string | null {
  const text = input.trim();
  if (!text) return null;
  if (MEET_CODE.test(text.toLowerCase())) return text.toLowerCase();
  let url: URL;
  try {
    url = new URL(/^[a-z]+:\/\//i.test(text) ? text : `https://${text}`);
  } catch {
    return null;
  }
  if (url.hostname.toLowerCase() !== "meet.google.com") return null;
  const code = url.pathname.replace(/^\/+|\/+$/g, "").toLowerCase();
  return MEET_CODE.test(code) ? code : null;
}
