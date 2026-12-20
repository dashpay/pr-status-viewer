// The mock's meetings: the made-up data is a state core's rules can make, the
// calls look up and file what the register would, and this computer's part
// (the meetings waiting to be drafted, Google Meet) answers as the runner
// does.
import { describe, expect, it } from "vitest";
import { DecisionsError } from "../api";
import type { DraftFiling, NewDecision } from "../types";
import { MOCK_VIEWER } from "./data";
import { createMockDecisionsApi, type MockDecisionsOptions } from "./mockApi";
import {
  MOCK_BRING_IN_OFF,
  MOCK_CONFIRMED_AS,
  MOCK_GOOGLE_EMAIL,
  MOCK_MEETING_PEOPLE,
  MOCK_QUEUE_CAP,
  MOCK_QUEUE_PRESS_DRAFT_IT,
  MOCK_QUEUE_RUNNER_OFF,
  MOCK_QUEUE_SWITCH_OFF,
} from "./meetings";

const NOW = Date.UTC(2026, 11, 18, 12);
const mock = (options: MockDecisionsOptions = {}) => createMockDecisionsApi({ latencyMs: 0, now: NOW, simulateRunner: false, ...options });
const ON = { enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: true, answerWhatsLeft: false, runQa: false };

async function refusal(pending: Promise<unknown>): Promise<DecisionsError> {
  try {
    await pending;
  } catch (e) {
    if (e instanceof DecisionsError) return e;
    throw e;
  }
  throw new Error("it was not refused");
}

const decisionFiling = (extra: Partial<NewDecision> = {}): DraftFiling => ({
  kind: "decision",
  filing: {
    question: "Which host runs the decisions service?",
    whyItMatters: "The team needs one place for it before January.",
    decider: MOCK_VIEWER,
    project: null,
    area: null,
    cannotBeUndone: false,
    gradingDepth: "full",
    options: ["A small server", "The build Mac"].map((title, i) => ({
      id: "AB"[i],
      title,
      whatItMeans: `Run it on ${title.toLowerCase()}.`,
      pros: [],
      cons: [],
      whatHappensNext: "Set it up this week.",
      effort: "small",
      canBeUndone: true,
      source: "filer",
    })),
    authorPick: null,
    links: [],
    linkedDecisions: [],
    readAt: [],
    dueAt: null,
    visibility: "team",
    ...extra,
  },
});

describe("the made-up meetings", () => {
  it("should list the viewer's own, newest first: those with drafts that wait, or all", async () => {
    const api = mock();
    const ids = async (show?: "open" | "all") => (await api.meetings({ show })).items.map((v) => [v.meeting.id, v.newDrafts]);
    expect(await ids()).toEqual([
      ["M-4", 4],
      ["M-3", 1],
    ]);
    // The meeting brought in twenty days ago shows its drafts expired, and nothing waits.
    expect(await ids("all")).toEqual([
      ["M-4", 4],
      ["M-3", 1],
      ["M-2", 0],
    ]);
    const old = await api.meeting("M-2");
    expect(old.meeting.drafts.map((d) => d.state.state)).toEqual(["expired", "discarded"]);
    expect(old.meeting.drafts.every((d) => d.content == null)).toBe(true);
  });

  it("should hold a complete expectation, a question, a decision and one that names nobody, and a draft confirmed as a question", async () => {
    const api = mock();
    const standup = (await api.meeting("M-4")).meeting;
    expect(standup.drafts.map((d) => [d.kind, d.content?.proposal.who?.kind ?? null])).toEqual([
      ["expectation", "person"],
      ["question", "person"],
      ["decision", "person"],
      ["expectation", null],
    ]);
    expect(standup.drafts[3].content?.proposal.whoNamed).toBe("the mobile people");
    const wallet = (await api.meeting("M-3")).meeting;
    expect(wallet.drafts[0].state).toMatchObject({ state: "confirmed", record: { kind: "question", id: MOCK_CONFIRMED_AS } });
    // The record it became is the viewer's own question.
    expect((await api.question(MOCK_CONFIRMED_AS)).question.askedBy).toBe(MOCK_VIEWER);
    // Everyone a draft names may sign in.
    const people = (await api.people()).map((p) => p.login);
    for (const who of MOCK_MEETING_PEOPLE) expect(people).toContain(who);
  });

  it("should say another person's meeting is not found, as one that does not exist", async () => {
    const api = mock();
    await expect(refusal(api.meeting("M-1"))).resolves.toMatchObject({ code: "not_found", message: "There is no meeting M-1." });
    await expect(refusal(api.discardMeetingDraft("M-1", "d1", { expectedVersion: 1 }))).resolves.toMatchObject({ code: "not_found" });
  });

  it("should have none without the team's service", async () => {
    await expect(refusal(mock({ state: "unreachable" }).meetings({}))).resolves.toMatchObject({ code: "unavailable" });
  });
});

describe("confirming", () => {
  it("should file a complete expectation as the viewer, erase the draft and announce the change", async () => {
    const api = mock();
    const seen: string[] = [];
    await api.onChange((c) => seen.push(c.subject));
    const result = await api.confirmMeetingDraft("M-4", "d1", { expectedVersion: 1 });
    expect(result.record.kind).toBe("expectation");
    expect(result.decision).toBeNull();
    const filed = await api.expectation(result.record.id);
    expect(filed.expectation).toMatchObject({ what: "The wallet sync fix is merged", expectedBy: MOCK_VIEWER, expectedOf: { kind: "person", login: "bruno" } });
    expect(result.meeting.meeting.version).toBe(2);
    expect(result.meeting.meeting.drafts[0]).toMatchObject({ content: null, state: { state: "confirmed", record: result.record } });
    expect(result.meeting.newDrafts).toBe(3);
    expect(seen).toContain("meeting");
  });

  it("should ask a decision to be completed, and file the completed one for the team", async () => {
    const api = mock();
    const refused = await refusal(api.confirmMeetingDraft("M-4", "d3", { expectedVersion: 1 }));
    expect(refused).toMatchObject({ code: "invalid_input", problems: [{ field: "filing" }] });
    const restricted = await refusal(api.confirmMeetingDraft("M-4", "d3", { expectedVersion: 1, filing: decisionFiling({ visibility: "restricted" }) }));
    expect(restricted.problems[0].field).toBe("filing.filing.visibility");
    const result = await api.confirmMeetingDraft("M-4", "d3", { expectedVersion: 1, filing: decisionFiling() });
    expect(result.record).toMatchObject({ kind: "decision" });
    expect(result.decision?.decision).toMatchObject({ id: result.record.id, visibility: "team", decider: MOCK_VIEWER });
  });

  it("should ask whom an expectation is of when the meeting named nobody the register knows", async () => {
    const error = await refusal(mock().confirmMeetingDraft("M-4", "d4", { expectedVersion: 1 }));
    expect(error.problems.map((p) => p.field)).toEqual(["who", "due"]);
  });

  it("should refuse a change made against an old version, with the version it has now", async () => {
    const api = mock();
    await api.discardMeetingDraft("M-4", "d2", { expectedVersion: 1 });
    await expect(refusal(api.editMeetingDraft("M-4", "d1", { expectedVersion: 1, proposal: (await api.meeting("M-4")).meeting.drafts[0].content!.proposal }))).resolves.toMatchObject({
      code: "version_conflict",
      currentVersion: 2,
    });
  });
});

describe("this computer's meetings", () => {
  it("should say why a meeting waits, as the runner would now", async () => {
    const api = mock();
    const waiting = async () => (await api.meetingQueue()).find((e) => e.state === "waiting")?.reason;
    expect((await api.meetingQueue()).map((e) => e.state)).toEqual(["drafting", "waiting", "failed", "waiting"]);
    expect(await waiting()).toBe(MOCK_QUEUE_RUNNER_OFF);
    await api.setRunnerSettings({ ...ON, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    expect(await waiting()).toBe(MOCK_QUEUE_SWITCH_OFF);
    await api.setRunnerSettings(ON);
    expect(await waiting()).toBe(MOCK_QUEUE_CAP);
  });

  it("should draft a meeting read from Google only once the person presses Draft it", async () => {
    const api = mock();
    const google = async () => (await api.meetingQueue()).find((e) => e.id === "mq_5c8e")!;
    expect(await google()).toMatchObject({ source: "notes", needsApproval: true, reason: MOCK_QUEUE_RUNNER_OFF });
    await expect(refusal(api.draftMeeting("mq_5c8e"))).resolves.toMatchObject({ code: "not_allowed", message: MOCK_QUEUE_RUNNER_OFF });
    await api.setRunnerSettings(ON);
    expect((await google()).reason).toBe(MOCK_QUEUE_PRESS_DRAFT_IT);
    // A pasted meeting is the person's own choice, and never waits for it.
    expect((await api.meetingQueue()).filter((e) => e.needsApproval).map((e) => e.id)).toEqual(["mq_5c8e"]);
    expect(await api.draftMeeting("mq_5c8e")).toMatchObject({ needsApproval: false, reason: null });
    await expect(refusal(api.draftMeeting("mq_9b4c"))).resolves.toMatchObject({ code: "invalid_transition" });
    await expect(refusal(api.draftMeeting("mq_gone"))).resolves.toMatchObject({ code: "not_found" });
  });

  it("should take pasted text only with both switches on, and only text within the limit", async () => {
    const api = mock();
    const request = { title: "Design review", heldAt: new Date(NOW).toISOString(), text: "Ana: the new icons are ready." };
    await expect(refusal(api.bringInMeeting(request))).resolves.toMatchObject({ code: "not_allowed", message: MOCK_BRING_IN_OFF });
    await api.setRunnerSettings(ON);
    const empty = await refusal(api.bringInMeeting({ ...request, text: "  ", title: "" }));
    expect(empty.problems.map((p) => p.field)).toEqual(["title", "text"]);
    const long = await refusal(api.bringInMeeting({ ...request, text: "x".repeat(200_001) }));
    expect(long.problems).toEqual([{ field: "text", message: "The text is 200001 characters long; the most is 200000." }]);
    const entry = await api.bringInMeeting(request);
    expect(entry).toMatchObject({ title: "Design review", state: "waiting", chars: 29, source: "pasted", needsApproval: false });
    expect(Date.parse(entry.forgetAt) - Date.parse(entry.arrivedAt)).toBe(24 * 3_600_000);
    expect((await api.meetingQueue())[0].id).toBe(entry.id);
    await api.forgetMeeting(entry.id);
    expect((await api.meetingQueue()).some((e) => e.id === entry.id)).toBe(false);
    await expect(refusal(api.forgetMeeting(entry.id))).resolves.toMatchObject({ code: "not_found" });
  });

  it("should hand in the drafts of a meeting once it is drafted, and keep its text no longer", async () => {
    const api = mock();
    await api.setRunnerSettings(ON);
    const entry = await api.bringInMeeting({ title: "Design review", heldAt: new Date(NOW).toISOString(), text: "Ana: the new icons are ready by Friday.\nBruno: fine." });
    (await api.meetingsMock()).finishDrafting(entry.id);
    expect((await api.meetingQueue()).some((e) => e.id === entry.id)).toBe(false);
    const [newest] = (await api.meetings({})).items;
    expect(newest.meeting).toMatchObject({ id: "M-5", title: "Design review", owner: MOCK_VIEWER });
    expect(newest.meeting.drafts[0].content?.quote).toBe("Ana: the new icons are ready by Friday.");
  });

  it("should sign in to Google and keep the series chosen by code", async () => {
    const api = mock();
    expect(await api.google()).toMatchObject({ state: "signedOut", email: null, notes: false });
    expect(await api.googleSignIn()).toMatchObject({ state: "signedIn", email: MOCK_GOOGLE_EMAIL, notes: true });
    expect((await api.setGoogleReading({ organized: true, series: ["abc-mnop-xyz", "abc-mnop-xyz"] })).reading).toEqual({ organized: true, series: ["abc-mnop-xyz"] });
    const bad = await refusal(api.setGoogleReading({ organized: true, series: ["https://meet.google.com/abc-mnop-xyz"] }));
    expect(bad.problems[0].field).toBe("series[0]");
    expect(await api.googleSignOut()).toMatchObject({ state: "signedOut", email: null });
  });

  it("should have none of it on the web page", async () => {
    const api = mock({ mode: "web" });
    for (const refused of [api.meetingQueue(), api.bringInMeeting({ title: "x", heldAt: new Date(NOW).toISOString(), text: "x" }), api.google(), api.googleSignIn()]) {
      await expect(refusal(refused)).resolves.toMatchObject({ code: "not_allowed" });
    }
    // The meetings themselves are the service's, so the page has them.
    expect((await api.meetings({})).items.length).toBe(2);
  });
});
