// The mock backend's copy of core's rules for meetings
// (`crates/decisions-core/src/meeting/mod.rs`): how one is handed in
// (`Meeting::from_filing`), what a proposal must be (`DraftProposal::problems`)
// and what it files as it stands (`DraftProposal::filing`), every way a draft
// changes (edit, confirm, discard, expire, each after `check_open`), and the
// view the owner sees (`api/meetings.rs`, `MeetingView::of`). Only the mock
// uses this; the UI shows what the backend's views say and never works a rule
// out itself. Every refusal carries the code and the sentence core maps
// `MeetingError` to (`api/error.rs`).
//
// The current time is always a parameter, as in core.

import { DecisionsError } from "../api";
import type {
  DraftFiling,
  DraftKind,
  DraftProposal,
  Login,
  Meeting,
  MeetingDraft,
  MeetingDraftId,
  MeetingDraftState,
  MeetingId,
  MeetingView,
  NewMeeting,
  Problem,
  RecordRef,
} from "../types";
import { invalid } from "./expectationEngine";

// Core's `limits.rs`.
export const MAX_MEETING_TITLE_CHARS = 120;
export const MAX_MEETING_TEXT_CHARS = 200_000;
export const MAX_MEETING_DRAFTS = 30;
export const MAX_MEETING_QUOTE_CHARS = 1000;
export const MAX_MEETING_NOTES_CHARS = 1000;
export const MAX_DRAFT_TEXT_CHARS = 300;
export const MAX_DRAFT_DETAIL_CHARS = 2000;
export const MAX_DRAFT_OPTIONS = 12;
export const MAX_DRAFT_OPTION_CHARS = 120;
export const MAX_NAME_CHARS = 100;
export const MEETING_DRAFT_DAYS = 14;

const DAY_MS = 86_400_000;

const iso = (t: number) => new Date(t).toISOString();

/** Core's `MeetingId::number`. */
export function meetingNumber(id: MeetingId): number {
  return Number(id.slice(2)) || 1;
}

/** Core's `MeetingDraftId::numbered`. */
export function draftId(number: number): MeetingDraftId {
  return `d${Math.min(999, Math.max(1, number))}`;
}

// ---------------------------------------------------------------------------
// Problems (validate.rs's helpers, with their sentences).
// ---------------------------------------------------------------------------

class Problems {
  readonly list: Problem[] = [];
  add(field: string, message: string) {
    this.list.push({ field, message });
  }
  /** Core's `Problems::at_most`. */
  atMost(field: string, what: string, text: string, max: number) {
    const length = [...text].length;
    if (length > max) this.add(field, `${what} is ${length} characters long; the most is ${max}.`);
  }
  /** Core's `Problems::text`: not empty, and within `max`. */
  text(field: string, what: string, text: string, max: number) {
    if (!text.trim()) this.add(field, `${what} is empty.`);
    else this.atMost(field, what, text, max);
  }
  /** Core's `Problems::count`. */
  count(field: string, what: string, length: number, max: number) {
    if (length > max) this.add(field, `There are ${length} ${what}; the most is ${max}.`);
  }
  /** A one-line text that must not be empty: core's checks of a title and a draft's text. */
  line(field: string, what: string, text: string, max: number) {
    const trimmed = text.trim();
    if (!trimmed) {
      this.add(field, `${what} is empty.`);
      return;
    }
    if (trimmed.includes("\n")) this.add(field, `${what} must be one line.`);
    this.atMost(field, what, trimmed, max);
  }
}

// ---------------------------------------------------------------------------
// What a draft proposes (DraftProposal).
// ---------------------------------------------------------------------------

/** Core's `DraftProposal::problems`: everything wrong with its shape, with fields under `prefix`. */
export function proposalProblems(proposal: DraftProposal, prefix = ""): Problem[] {
  const field = (name: string) => (prefix ? `${prefix}.${name}` : name);
  const problems = new Problems();
  problems.line(field("text"), "The text", proposal.text, MAX_DRAFT_TEXT_CHARS);
  problems.atMost(field("detail"), "The detail", proposal.detail, MAX_DRAFT_DETAIL_CHARS);
  problems.atMost(field("whoNamed"), "The name", proposal.whoNamed, MAX_NAME_CHARS);
  if (proposal.kind === "decision" && proposal.who?.kind === "team") {
    problems.add(field("who"), "A decision is taken by one person. Name a person, not a team.");
  }
  problems.count(field("options"), "options", proposal.options.length, MAX_DRAFT_OPTIONS);
  proposal.options.forEach((option, index) => {
    const at = field(`options[${index}]`);
    const trimmed = option.trim();
    if (!trimmed) {
      problems.add(at, "The option is empty.");
      return;
    }
    if (trimmed.includes("\n")) problems.add(at, "An option must be one line.");
    problems.atMost(at, "The option", trimmed, MAX_DRAFT_OPTION_CHARS);
  });
  return problems.list;
}

/**
 * Core's `DraftProposal::filing`: the filing the proposal makes as it stands.
 * An expectation needs whom it is of and a date, a question whom it is for,
 * and a decision always needs its options written out by a person.
 */
export function proposalFiling(proposal: DraftProposal): { filing: DraftFiling } | { problems: Problem[] } {
  const problems = new Problems();
  switch (proposal.kind) {
    case "decision":
      problems.add("filing", "A decision needs its options written out. Edit it before confirming.");
      return { problems: problems.list };
    case "expectation": {
      if (!proposal.who) problems.add("who", "Name whom it is expected of.");
      if (!proposal.due) problems.add("due", "Give the date it is expected by.");
      if (!proposal.who || !proposal.due) return { problems: problems.list };
      return {
        filing: {
          kind: "expectation",
          filing: {
            what: proposal.text.trim(),
            why: proposal.detail.trim(),
            expectedOf: proposal.who,
            due: proposal.due,
            parent: null,
            project: proposal.project,
            about: [],
          },
        },
      };
    }
    case "question":
      if (!proposal.who) {
        problems.add("who", "Name whom the question is for.");
        return { problems: problems.list };
      }
      return {
        filing: {
          kind: "question",
          filing: {
            question: proposal.text.trim(),
            context: proposal.detail.trim(),
            askedOf: proposal.who,
            choices: proposal.options.map((o) => o.trim()),
            project: proposal.project,
            blocks: [],
            threads: [],
          },
        },
      };
  }
}

/** A proposal as it is kept: its texts trimmed, in core's field order. */
function trimmed(proposal: DraftProposal): DraftProposal {
  return {
    kind: proposal.kind,
    text: proposal.text.trim(),
    detail: proposal.detail.trim(),
    who: proposal.who,
    whoNamed: proposal.whoNamed.trim(),
    due: proposal.due,
    options: proposal.options.map((o) => o.trim()),
    project: proposal.project,
  };
}

// ---------------------------------------------------------------------------
// Handing a meeting in (NewMeeting, Meeting::from_filing).
// ---------------------------------------------------------------------------

/** Core's `NewMeeting::problems`. */
export function newMeetingProblems(filing: NewMeeting): Problem[] {
  const problems = new Problems();
  problems.line("title", "The title", filing.title, MAX_MEETING_TITLE_CHARS);
  problems.atMost("notes", "The notes", filing.notes, MAX_MEETING_NOTES_CHARS);
  problems.count("drafts", "drafts", filing.drafts.length, MAX_MEETING_DRAFTS);
  filing.drafts.forEach((draft, index) => {
    const prefix = `drafts[${index}]`;
    problems.list.push(...proposalProblems(draft.proposal, `${prefix}.proposal`));
    problems.text(`${prefix}.quote`, "The quote", draft.quote, MAX_MEETING_QUOTE_CHARS);
    problems.atMost(`${prefix}.saidBy`, "The name", draft.saidBy, MAX_NAME_CHARS);
  });
  return problems.list;
}

/** Core's `Meeting::from_filing`: every draft new, numbered from `d1`, at version 1. Throws every problem, not only the first. */
export function meetingFromFiling(filing: NewMeeting, id: MeetingId, owner: Login, now: number): Meeting {
  const problems = newMeetingProblems(filing);
  if (problems.length) throw invalid(problems);
  return {
    id,
    title: filing.title.trim(),
    heldAt: filing.heldAt,
    source: filing.source,
    owner,
    notes: filing.notes.trim(),
    skipped: filing.skipped,
    drafts: filing.drafts.map((draft, index) => ({
      id: draftId(index + 1),
      kind: draft.proposal.kind,
      content: { proposal: trimmed(draft.proposal), quote: draft.quote.trim(), saidBy: draft.saidBy.trim() },
      edited: false,
      state: { state: "new" },
    })),
    version: 1,
    createdAt: iso(now),
    updatedAt: iso(now),
  };
}

// ---------------------------------------------------------------------------
// What is worked out of a meeting.
// ---------------------------------------------------------------------------

/** Core's `Meeting::new_drafts`. */
export function newDraftCount(meeting: Meeting): number {
  return meeting.drafts.filter((d) => d.state.state === "new").length;
}

/** Core's `Meeting::is_open`: a draft still waits for the owner. */
export function isOpenMeeting(meeting: Meeting): boolean {
  return newDraftCount(meeting) > 0;
}

/** Core's `Meeting::expires_at`. */
export function meetingExpiresAt(meeting: Meeting): string {
  return iso(Date.parse(meeting.createdAt) + MEETING_DRAFT_DAYS * DAY_MS);
}

/** Core's `MeetingDraftState::label`, lower-cased as core's sentences write it. */
const STATE_WORD: Record<MeetingDraftState["state"], string> = {
  new: "new",
  confirmed: "confirmed",
  discarded: "discarded",
  expired: "expired",
};

/** Core's `article`. */
function article(kind: DraftKind): string {
  return kind === "expectation" ? "an expectation" : `a ${kind}`;
}

// ---------------------------------------------------------------------------
// Changes (check_open, filing_for, edit, confirm, discard, expire).
// ---------------------------------------------------------------------------

/**
 * Core's `Meeting::check_open`: the meeting is at `expectedVersion` and the
 * draft exists and is new. Refuses as core's `ApiError` does:
 * `version_conflict` with the current version, `not_found`, or
 * `invalid_transition`.
 */
export function checkOpen(meeting: Meeting, draft: MeetingDraftId, expectedVersion: number): MeetingDraft {
  if (meeting.version !== expectedVersion) {
    throw new DecisionsError({
      code: "version_conflict",
      message: `The meeting has changed since it was read: it is at version ${meeting.version}, not ${expectedVersion}.`,
      currentVersion: meeting.version,
    });
  }
  const found = meeting.drafts.find((d) => d.id === draft);
  if (!found) throw new DecisionsError({ code: "not_found", message: `The meeting has no draft ${draft}.` });
  if (found.state.state !== "new") {
    throw new DecisionsError({
      code: "invalid_transition",
      message: `Draft ${draft} is ${STATE_WORD[found.state.state]} and can no longer be changed.`,
    });
  }
  return found;
}

/** Core's `WrongKind`, as `ApiError` writes it: a problem at `filing`. */
function wrongKind(draft: MeetingDraftId, kind: DraftKind, filed: DraftKind): DecisionsError {
  return invalid([{ field: "filing", message: `Draft ${draft} is ${article(kind)}, not ${article(filed)}.` }]);
}

/** Core's `Meeting::filing_for`: the filing the person sent, of the draft's kind, or the draft's own proposal as it stands. */
export function filingFor(meeting: Meeting, draft: MeetingDraftId, expectedVersion: number, sent: DraftFiling | null | undefined): DraftFiling {
  const found = checkOpen(meeting, draft, expectedVersion);
  if (sent) {
    if (sent.kind !== found.kind) throw wrongKind(draft, found.kind, sent.kind);
    return sent;
  }
  if (!found.content) {
    throw new DecisionsError({ code: "invalid_transition", message: `Draft ${draft} is new and can no longer be changed.` });
  }
  const made = proposalFiling(found.content.proposal);
  if ("problems" in made) throw invalid(made.problems);
  return made.filing;
}

const changed = (meeting: Meeting, now: number): Meeting => ({ ...meeting, version: meeting.version + 1, updatedAt: iso(now) });

/** Settles a draft: its new state, what it held erased, and the notes with the last new draft. */
function settle(meeting: Meeting, draft: MeetingDraftId, state: MeetingDraftState): Meeting {
  const drafts = meeting.drafts.map((d) => (d.id === draft ? { ...d, content: null, state } : d));
  const next = { ...meeting, drafts };
  return isOpenMeeting(next) ? next : { ...next, notes: "" };
}

/** Core's `Meeting::edit`: replaces what a new draft proposes. Its kind stays. */
export function editDraft(meeting: Meeting, draft: MeetingDraftId, expectedVersion: number, proposal: DraftProposal, now: number): Meeting {
  const kind = checkOpen(meeting, draft, expectedVersion).kind;
  if (proposal.kind !== kind) throw wrongKind(draft, kind, proposal.kind);
  const problems = proposalProblems(proposal, "proposal");
  if (problems.length) throw invalid(problems);
  const drafts = meeting.drafts.map((d) =>
    d.id === draft ? { ...d, content: d.content ? { ...d.content, proposal: trimmed(proposal) } : null, edited: true } : d,
  );
  return changed({ ...meeting, drafts }, now);
}

/** Core's `Meeting::confirm`: the draft became `record`, and what it held is erased. */
export function confirmDraft(meeting: Meeting, draft: MeetingDraftId, expectedVersion: number, record: RecordRef, now: number): Meeting {
  checkOpen(meeting, draft, expectedVersion);
  return changed(settle(meeting, draft, { state: "confirmed", record, at: iso(now) }), now);
}

/** Core's `Meeting::discard`: the draft is thrown away, and what it held is erased. */
export function discardDraft(meeting: Meeting, draft: MeetingDraftId, expectedVersion: number, now: number): Meeting {
  checkOpen(meeting, draft, expectedVersion);
  return changed(settle(meeting, draft, { state: "discarded", at: iso(now) }), now);
}

/**
 * Core's `Meeting::expire`: every draft still new 14 days after the meeting
 * was handed in expires, and what it held is erased. The version stays:
 * nobody moved. `changed` is false when there was nothing to expire.
 */
export function expireMeeting(meeting: Meeting, now: number): { meeting: Meeting; changed: boolean } {
  if (now < Date.parse(meetingExpiresAt(meeting)) || !isOpenMeeting(meeting)) return { meeting, changed: false };
  const at = iso(now);
  const drafts = meeting.drafts.map((d) => (d.state.state === "new" ? { ...d, content: null, state: { state: "expired" as const, at } } : d));
  return { meeting: { ...meeting, drafts, notes: "", updatedAt: at }, changed: true };
}

/** Core's `MeetingView::of`: drafts left too long show expired, even before the store wrote that down. */
export function meetingViewOf(meeting: Meeting, now: number): MeetingView {
  const shown = expireMeeting(meeting, now).meeting;
  return { meeting: shown, newDrafts: newDraftCount(shown), expiresAt: meetingExpiresAt(shown) };
}
