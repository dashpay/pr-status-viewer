// The mock's copy of core's rules for meetings, held to the same cases as
// core's own tests (`crates/decisions-core/src/meeting/mod.rs` and
// `api/meetings.rs`), and to core's fixture: the example in `meeting/wire.rs`
// is replayed through these rules, change by change, and must come out as the
// file shows it.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/meeting.json";
import { DecisionsError } from "../api";
import type { DraftProposal, Meeting, NewMeeting, NewMeetingDraft } from "../types";
import {
  MAX_MEETING_DRAFTS,
  confirmDraft,
  discardDraft,
  editDraft,
  expireMeeting,
  filingFor,
  isOpenMeeting,
  meetingFromFiling,
  meetingViewOf,
  newDraftCount,
  newMeetingProblems,
  proposalFiling,
} from "./meetingEngine";

/** Ten in the morning UTC on a day of December 2026 (core's `morning`), or of a later month. */
const morning = (day: number, month = 12, year = 2026) => Date.UTC(year, month - 1, day, 10);
const at = (t: number) => new Date(t).toISOString();

// Core's `meeting::testing` drafts, word for word.
const expectationDraft = (): NewMeetingDraft => ({
  proposal: {
    kind: "expectation",
    text: "The wallet sync fix is merged",
    detail: "It blocks the next testnet build.",
    who: { kind: "person", login: "bruno" },
    whoNamed: "Bruno",
    due: "2026-12-22",
    options: [],
    project: "dashpay/platform",
  },
  quote: "Bruno: I can have the sync fix merged by Tuesday.",
  saidBy: "Bruno",
});
const questionDraft = (): NewMeetingDraft => ({
  proposal: {
    kind: "question",
    text: "Do we ship the light client in 5.2?",
    detail: "",
    who: { kind: "person", login: "petra" },
    whoNamed: "Petra",
    due: null,
    options: ["Yes", "No"],
    project: null,
  },
  quote: "Ana: we should ask Petra whether the light client ships in 5.2.",
  saidBy: "Ana",
});
const decisionDraft = (): NewMeetingDraft => ({
  proposal: {
    kind: "decision",
    text: "Which host runs the decisions service?",
    detail: "The team needs one place for it before January.",
    who: { kind: "person", login: "sam" },
    whoNamed: "Sam",
    due: null,
    options: ["A small server", "The build Mac"],
    project: null,
  },
  quote: "Sam will decide where the decisions service runs.",
  saidBy: "Ana",
});
const newMeeting = (): NewMeeting => ({
  title: "Platform standup",
  heldAt: at(morning(18)),
  source: "pasted",
  notes: "Two people spoke over each other at the end; I left that part out.",
  skipped: 1,
  drafts: [expectationDraft(), questionDraft(), decisionDraft()],
});

const meeting = (): Meeting => meetingFromFiling(newMeeting(), "M-4", "sam", morning(18));

/** The refusal of a call, as the API says it. */
function refusal(run: () => unknown): DecisionsError {
  try {
    run();
  } catch (e) {
    if (e instanceof DecisionsError) return e;
    throw e;
  }
  throw new Error("it was not refused");
}

describe("handing a meeting in", () => {
  it("should number the drafts and start them new, at version 1", () => {
    const m = meeting();
    expect(m.version).toBe(1);
    expect(newDraftCount(m)).toBe(3);
    expect(isOpenMeeting(m)).toBe(true);
    expect(m.drafts.map((d) => d.id)).toEqual(["d1", "d2", "d3"]);
    expect(m.drafts[1].kind).toBe("question");
    expect(m.drafts.every((d) => d.content != null && !d.edited)).toBe(true);
  });

  it("should refuse a bad title, a draft without a quote, an empty text and a decision for a team, naming every problem", () => {
    const bad = newMeeting();
    bad.title = "Two\nlines";
    bad.drafts[0].quote = "  ";
    bad.drafts[1].proposal.text = "";
    bad.drafts[2].proposal.who = { kind: "team", team: "mobile" };
    const error = refusal(() => meetingFromFiling(bad, "M-1", "sam", morning(18)));
    expect(error.code).toBe("invalid_input");
    expect(error.problems.map((p) => p.field)).toEqual(["title", "drafts[0].quote", "drafts[1].proposal.text", "drafts[2].proposal.who"]);
    expect(error.problems[3].message).toBe("A decision is taken by one person. Name a person, not a team.");
  });

  it("should refuse more drafts than the limit", () => {
    const many = { ...newMeeting(), drafts: Array.from({ length: MAX_MEETING_DRAFTS + 1 }, expectationDraft) };
    const problems = newMeetingProblems(many);
    expect(problems).toEqual([{ field: "drafts", message: "There are 31 drafts; the most is 30." }]);
  });
});

describe("changing a draft", () => {
  it("should edit a new draft, keep its kind, trim it and raise the version", () => {
    const m = meeting();
    const proposal: DraftProposal = { ...m.drafts[0].content!.proposal, due: "2026-12-23", text: "  The wallet sync fix is merged and released " };
    const edited = editDraft(m, "d1", 1, proposal, morning(19));
    expect(edited.version).toBe(2);
    expect(edited.drafts[0].content!.proposal).toMatchObject({ text: "The wallet sync fix is merged and released", due: "2026-12-23" });
    expect(edited.drafts[0].edited).toBe(true);
    const other = refusal(() => editDraft(edited, "d1", 2, { ...proposal, kind: "question" }, morning(19)));
    expect(other).toMatchObject({ code: "invalid_input", problems: [{ field: "filing", message: "Draft d1 is an expectation, not a question." }] });
    const empty = refusal(() => editDraft(edited, "d1", 2, { ...proposal, text: " " }, morning(19)));
    expect(empty.problems).toEqual([{ field: "proposal.text", message: "The text is empty." }]);
  });

  it("should refuse a change made against an old version, with the version it has now", () => {
    const m = discardDraft(meeting(), "d2", 1, morning(19));
    const error = refusal(() => discardDraft(m, "d3", 1, morning(19)));
    expect(error).toMatchObject({
      code: "version_conflict",
      currentVersion: 2,
      message: "The meeting has changed since it was read: it is at version 2, not 1.",
    });
  });

  it("should erase a draft once it is confirmed or discarded, and the notes with the last new one", () => {
    let m = confirmDraft(meeting(), "d1", 1, { kind: "expectation", id: "E-7" }, morning(19));
    m = discardDraft(m, "d2", 2, morning(19));
    expect(m.drafts[0]).toMatchObject({ content: null, state: { state: "confirmed", record: { kind: "expectation", id: "E-7" }, at: at(morning(19)) } });
    expect(m.drafts[1].content).toBeNull();
    expect(newDraftCount(m)).toBe(1);
    expect(m.notes).not.toBe("");
    expect(refusal(() => discardDraft(m, "d1", 3, morning(19)))).toMatchObject({
      code: "invalid_transition",
      message: "Draft d1 is confirmed and can no longer be changed.",
    });
    m = discardDraft(m, "d3", 3, morning(19));
    expect(isOpenMeeting(m)).toBe(false);
    expect(m.notes).toBe("");
  });

  it("should say a draft that is not there is not found", () => {
    expect(refusal(() => filingFor(meeting(), "d9", 1, null))).toMatchObject({ code: "not_found", message: "The meeting has no draft d9." });
  });

  it("should expire new drafts after fourteen days, erase them, and keep the version", () => {
    const m = discardDraft(meeting(), "d2", 1, morning(19));
    expect(expireMeeting(m, morning(31)).changed).toBe(false);
    const late = morning(1, 1, 2027);
    const { meeting: expired, changed } = expireMeeting(m, late);
    expect(changed).toBe(true);
    expect(expired.version).toBe(2);
    expect(expired.drafts[0].state).toEqual({ state: "expired", at: at(late) });
    expect(expired.drafts.every((d) => d.content == null)).toBe(true);
    expect(expired.notes).toBe("");
    expect(expireMeeting(expired, late).changed).toBe(false);
  });
});

describe("the filing a confirmation makes", () => {
  it("should file a complete expectation or question as it stands, and never a decision", () => {
    const m = meeting();
    const expectation = filingFor(m, "d1", 1, null);
    expect(expectation).toEqual({
      kind: "expectation",
      filing: {
        what: "The wallet sync fix is merged",
        why: "It blocks the next testnet build.",
        expectedOf: { kind: "person", login: "bruno" },
        due: "2026-12-22",
        parent: null,
        project: "dashpay/platform",
        about: [],
      },
    });
    expect(filingFor(m, "d2", 1, null)).toMatchObject({ kind: "question", filing: { choices: ["Yes", "No"], askedOf: { kind: "person", login: "petra" } } });
    const decision = refusal(() => filingFor(m, "d3", 1, null));
    expect(decision.code).toBe("invalid_input");
    expect(decision.problems).toEqual([{ field: "filing", message: "A decision needs its options written out. Edit it before confirming." }]);
  });

  it("should ask for whom and by when of an expectation that lacks them, and whom of a question", () => {
    const m = meeting();
    const incomplete = { ...m.drafts[0].content!.proposal, who: null, due: null };
    const made = proposalFiling(incomplete);
    expect("problems" in made && made.problems.map((p) => p.field)).toEqual(["who", "due"]);
    const question = proposalFiling({ ...m.drafts[1].content!.proposal, who: null });
    expect("problems" in question && question.problems).toEqual([{ field: "who", message: "Name whom the question is for." }]);
  });

  it("should refuse a filing of another kind than the draft", () => {
    const m = meeting();
    const question = filingFor(m, "d2", 1, null);
    expect(refusal(() => filingFor(m, "d1", 1, question))).toMatchObject({
      code: "invalid_input",
      message: "filing: Draft d1 is an expectation, not a question.",
    });
  });
});

describe("the view", () => {
  it("should show drafts left too long as expired, without what they held", () => {
    const m = meetingFromFiling(newMeeting(), "M-1", "sam", morning(18));
    const fresh = meetingViewOf(m, morning(19));
    expect(fresh.newDrafts).toBe(3);
    expect(fresh.expiresAt).toBe(at(morning(1, 1, 2027)));
    const late = meetingViewOf(m, morning(2, 1, 2027));
    expect(late.newDrafts).toBe(0);
    expect(late.meeting.drafts.every((d) => d.content == null && d.state.state === "expired")).toBe(true);
    // Only the view: the record itself is unchanged.
    expect(m.drafts.every((d) => d.state.state === "new")).toBe(true);
  });
});

describe("core's fixture", () => {
  it("should come out as core's fixture shows it when its example is replayed change by change", () => {
    // Sam pastes the notes of the platform standup and a thread drafts an
    // expectation, a question and a decision. Sam moves the expectation's
    // date by a day and confirms it as E-7, and throws the question away.
    let m = meeting();
    const proposal = { ...m.drafts[0].content!.proposal, due: "2026-12-23" };
    m = editDraft(m, "d1", 1, proposal, morning(18));
    m = confirmDraft(m, "d1", 2, { kind: "expectation", id: "E-7" }, morning(19));
    m = discardDraft(m, "d2", 3, morning(19));

    // Core writes whole seconds without a fraction; a JavaScript date writes `.000`.
    const core = JSON.parse(JSON.stringify(fixture).replace(/(\d\d:\d\d:\d\d)Z/g, "$1.000Z")) as Meeting;
    expect(m).toEqual(core);
    // Field for field, in core's order.
    expect(Object.keys(m)).toEqual(Object.keys(fixture));
    expect(Object.keys(m.drafts[2])).toEqual(Object.keys(fixture.drafts[2]));
    expect(Object.keys(m.drafts[2].content!)).toEqual(Object.keys(fixture.drafts[2].content!));
    expect(Object.keys(m.drafts[2].content!.proposal)).toEqual(Object.keys(fixture.drafts[2].content!.proposal));
    expect(Object.keys(m.drafts[0].state)).toEqual(Object.keys(fixture.drafts[0].state));
  });
});
