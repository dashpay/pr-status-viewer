// Meetings in the mock backend: made-up meetings, kept in memory, and the
// calls of the contract over them. Every rule is `meetingEngine.ts`, the mock's
// copy of core's; this file only looks up what those rules ask about and files
// the record a confirmation makes through the rest of the mock, as the
// register's engine files it through the usual rules, and announces each
// change.
//
// Also the desktop app's own part, which no register holds: the meetings
// whose text is on this computer (`meetingQueue`), and reading Google Meet.
//
// The made-up meetings are handed in and changed through the rules, step by
// step: one with a complete expectation, a question, a decision and an
// expectation that names nobody the register knows; one with a draft
// confirmed as a question, one discarded and one still waiting; one whose
// drafts expired; and one of another person's, which the viewer never sees.
// Every name in them is made up.

import { DecisionsError, type DecisionsApi } from "../api";
import type {
  BringInMeetingRequest,
  DecisionView,
  DecisionsChange,
  DraftFiling,
  FileExpectationRequest,
  FileQuestionRequest,
  GoogleMeetStatus,
  Login,
  Meeting,
  MeetingId,
  MeetingQueueEntry,
  MeetingView,
  NewDecision,
  NewMeetingDraft,
  Page,
  Problem,
  RecordRef,
  RunnerSettings,
} from "../types";
import { invalid } from "./expectationEngine";
import {
  MAX_MEETING_TEXT_CHARS,
  MAX_MEETING_TITLE_CHARS,
  confirmDraft,
  discardDraft,
  editDraft,
  filingFor,
  meetingFromFiling,
  meetingNumber,
  meetingViewOf,
} from "./meetingEngine";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

const same = (a: string | null | undefined, b: string | null | undefined) =>
  a != null && b != null && a.toLowerCase() === b.toLowerCase();

/** The made-up people the meetings name. The mock's list of people holds them, so a draft that names one can be filed. */
export const MOCK_MEETING_PEOPLE: readonly string[] = ["ana", "bruno", "petra"];
/** Whom the made-up meeting of another person belongs to. */
const SOMEONE_ELSE = "ana";
/** The question a made-up draft was confirmed as. The questions mock holds it, asked by the viewer. */
export const MOCK_CONFIRMED_AS = "Q-5";

/** Why a meeting waits on this computer: the runner's own sentences. */
export const MOCK_QUEUE_RUNNER_OFF = "Turn on “This computer carries out decisions” in the Decisions settings to draft it.";
export const MOCK_QUEUE_SWITCH_OFF = "Turn on “Draft from meetings on this computer” in the Decisions settings to draft it.";
export const MOCK_QUEUE_CAP = "Today's cap of new threads is reached.";
export const MOCK_QUEUE_PRESS_DRAFT_IT = "Read from Google Meet. Press “Draft it” to have a thread draft it, or delete it.";
export const MOCK_QUEUE_FAILED = "The drafting thread handed in no report that could be checked. Bring the meeting in again to try once more.";
/** Why bringing in a meeting is refused while a switch is off. */
export const MOCK_BRING_IN_OFF =
  "Turn on “This computer carries out decisions” and “Draft from meetings on this computer” in the Decisions settings to bring in a meeting.";
/** Who the mock signs in to Google as. */
export const MOCK_GOOGLE_EMAIL = "sam@example.org";

/** The made-up meetings, built around `now`. The viewer's are M-2, M-3 and M-4; M-1 is another person's. */
export function mockMeetingData(now: number, viewer: Login): Meeting[] {
  const day = (offset: number) => new Date(now + offset * DAY).toISOString().slice(0, 10);
  const at = (offset: number) => new Date(now + offset).toISOString();
  const person = (login: Login) => ({ kind: "person" as const, login });
  const draft = (d: Omit<NewMeetingDraft["proposal"], "detail" | "options" | "project" | "due"> & Partial<NewMeetingDraft["proposal"]>, quote: string, saidBy: string): NewMeetingDraft => ({
    proposal: { detail: "", due: null, options: [], project: null, ...d },
    quote,
    saidBy,
  });

  // Another person's: never listed for the viewer, and not found when asked for.
  const theirs = meetingFromFiling(
    {
      title: "Mobile standup",
      heldAt: at(-2 * HOUR),
      source: "transcript",
      notes: "",
      skipped: 0,
      drafts: [draft({ kind: "question", text: "Does the share sheet need a new icon?", who: person("bruno"), whoNamed: "Bruno" }, "Ana: Bruno, does the share sheet need a new icon?", "Ana")],
    },
    "M-1",
    SOMEONE_ELSE,
    now - HOUR,
  );

  // Brought in twenty days ago: its drafts waited past their fourteen days, and the view shows them expired.
  let testnet = meetingFromFiling(
    {
      title: "Testnet review",
      heldAt: at(-20 * DAY - HOUR),
      source: "transcript",
      notes: "Bruno's microphone cut out twice; I left those parts out.",
      skipped: 0,
      drafts: [
        draft(
          { kind: "expectation", text: "The faucet is back up", who: person("bruno"), whoNamed: "Bruno", due: day(-17), project: "dashpay/platform" },
          "Bruno: I'll have the faucet back up by Friday.",
          "Bruno",
        ),
        draft({ kind: "question", text: "Do we reset testnet before the holidays?", who: person("petra"), whoNamed: "Petra", options: ["Yes", "No"] }, "Ana: Petra, do we reset testnet before the holidays?", "Ana"),
      ],
    },
    "M-2",
    viewer,
    now - 20 * DAY,
  );
  testnet = discardDraft(testnet, "d2", 1, now - 19 * DAY);

  // Almost three days ago: one draft confirmed as a question, one thrown away, one still waiting.
  let wallet = meetingFromFiling(
    {
      title: "Wallet planning",
      heldAt: at(-3 * DAY + HOUR),
      source: "transcriptAndNotes",
      notes: "The recording starts a few minutes in, so the start of the meeting is missing.",
      skipped: 2,
      drafts: [
        draft(
          { kind: "question", text: "Will the iOS build move to Xcode 17 before the 5.2 release?", who: { kind: "team", team: "mobile" }, whoNamed: "the mobile team", options: ["Yes", "No", "Not decided yet"], project: "dashpay/platform" },
          "Sam: we need to ask the mobile team whether the iOS build moves to Xcode 17 before 5.2.",
          "Sam",
        ),
        draft({ kind: "expectation", text: "The release notes are drafted", who: person("petra"), whoNamed: "Petra", due: day(1) }, "Petra: I can draft the release notes.", "Petra"),
        draft(
          {
            kind: "expectation",
            text: "The restore-from-seed screen has its final words",
            detail: "Testers read the old words as an error.",
            who: person("ana"),
            whoNamed: "Ana",
            due: day(5),
            project: "dashpay/platform",
          },
          "Ana: I'll get the restore screen's words final by next week.",
          "Ana",
        ),
      ],
    },
    "M-3",
    viewer,
    now - 3 * DAY + 2 * HOUR,
  );
  wallet = confirmDraft(wallet, "d1", 1, { kind: "question", id: MOCK_CONFIRMED_AS }, now - 3 * DAY + 2 * HOUR + 10 * MINUTE);
  wallet = discardDraft(wallet, "d2", 2, now - 3 * DAY + 2 * HOUR + 12 * MINUTE);

  // An hour ago: four drafts wait.
  const standup = meetingFromFiling(
    {
      title: "Platform standup",
      heldAt: at(-2 * HOUR),
      source: "pasted",
      notes: "Two people spoke over each other at the end; I left that part out.",
      skipped: 1,
      drafts: [
        draft(
          {
            kind: "expectation",
            text: "The wallet sync fix is merged",
            detail: "It blocks the next testnet build.",
            who: person("bruno"),
            whoNamed: "Bruno",
            due: day(4),
            project: "dashpay/platform",
          },
          "Bruno: I can have the sync fix merged before the end of the week.",
          "Bruno",
        ),
        draft(
          // The meeting said "by Friday", which a question is not filed with: the card shows no date.
          { kind: "question", text: "Do we ship the light client in 5.2?", who: person("petra"), whoNamed: "Petra", options: ["Yes", "No"], due: day(4) },
          "Ana: we should ask Petra whether the light client ships in 5.2.",
          "Ana",
        ),
        draft(
          {
            kind: "decision",
            text: "Which host runs the decisions service?",
            detail: "The team needs one place for it before January.",
            who: person(viewer),
            whoNamed: "Sam",
            options: ["A small server", "The build Mac"],
          },
          "Ana: Sam will decide where the decisions service runs.",
          "Ana",
        ),
        draft(
          { kind: "expectation", text: "The iOS build moves to the new signing key", who: null, whoNamed: "the mobile people", project: "dashpay/platform" },
          "Ana: the mobile people said they would move the iOS build to the new signing key.",
          "Ana",
        ),
      ],
    },
    "M-4",
    viewer,
    now - HOUR,
  );

  return [theirs, testnet, wallet, standup];
}

/** A meeting whose text is on this computer, as the mock keeps it: the reason it waits is worked out when it is read. */
interface QueueItem {
  entry: MeetingQueueEntry;
  /** Why it waits once both switches are on: the day's cap, or nothing. */
  waitsFor: string | null;
  /** The text, kept only to make the made-up drafts of it. */
  text: string;
}

/** The made-up meetings on this computer: one being drafted, one waiting, one whose drafting failed, and one read from Google that waits for "Draft it". */
export function mockQueueData(now: number): MeetingQueueEntry[] {
  const at = (ago: number) => new Date(now - ago).toISOString();
  const entry = (
    id: string,
    title: string,
    ago: number,
    rest: Pick<MeetingQueueEntry, "source" | "chars" | "state" | "reason"> & Partial<Pick<MeetingQueueEntry, "needsApproval">>,
  ): MeetingQueueEntry => ({
    id,
    title,
    heldAt: at(ago + 30 * MINUTE),
    arrivedAt: at(ago),
    forgetAt: new Date(now - ago + DAY).toISOString(),
    needsApproval: false,
    ...rest,
  });
  return [
    entry("mq_7d1e", "Design review", 10 * MINUTE, { source: "pasted", chars: 6210, state: "drafting", reason: null }),
    entry("mq_3f2a", "Mobile sync", 2 * HOUR, { source: "transcript", chars: 18_420, state: "waiting", reason: MOCK_QUEUE_CAP }),
    entry("mq_9b4c", "Release planning", 5 * HOUR, { source: "transcriptAndNotes", chars: 41_900, state: "failed", reason: MOCK_QUEUE_FAILED }),
    entry("mq_5c8e", "Wallet review", 6 * HOUR, { source: "notes", chars: 9_870, state: "waiting", reason: null, needsApproval: true }),
  ];
}

/** What the rest of the mock hands in. */
export interface MockMeetingsDeps {
  /** The made-up meetings to start from. */
  data: Meeting[];
  /** The made-up meetings on this computer. Empty on the web page, which has none. */
  queue: MeetingQueueEntry[];
  viewer: Login;
  /** `app` has this computer's queue and Google Meet; `web` has neither. */
  mode: "app" | "web";
  now(): number;
  wait(): Promise<void>;
  /** Throws while the team's service does not answer: there is no meeting on one computer alone. */
  guard(): void;
  /** The runner's settings as they are now. */
  runner(): RunnerSettings;
  /** Pretend this computer drafts what is brought in, a moment later. */
  simulateRunner: boolean;
  /** Files a team decision as the viewer, through the mock's rules. */
  fileDecision(filing: NewDecision): DecisionView;
  fileExpectation(request: FileExpectationRequest): Promise<{ expectation: { expectation: { id: string } } }>;
  fileQuestion(request: FileQuestionRequest): Promise<{ question: { question: { id: string } } }>;
  nextSeq(): number;
  emit(change: DecisionsChange): void;
}

export type MockMeetingsApi = Pick<
  DecisionsApi,
  | "meetings"
  | "meeting"
  | "editMeetingDraft"
  | "confirmMeetingDraft"
  | "discardMeetingDraft"
  | "bringInMeeting"
  | "meetingQueue"
  | "forgetMeeting"
  | "draftMeeting"
  | "google"
  | "googleSignIn"
  | "googleSignOut"
  | "setGoogleReading"
> & {
  /** Someone changes the meeting elsewhere (another window): its version goes up by one. `notify: false` holds back the change event. */
  simulateMeetingChange(id: MeetingId, notify?: boolean): void;
  /** The runner finishes drafting a meeting on this computer: it leaves the queue and its drafts reach the register. */
  finishDrafting(id: string): void;
};

const SIGNED_OUT: GoogleMeetStatus = {
  state: "signedOut",
  email: null,
  notes: false,
  reading: { organized: false, series: [] },
  lastReadAt: null,
  message: null,
  signInKept: false,
};

const MEET_CODE = /^[a-z]{3}-[a-z]{4}-[a-z]{3}$/;

export function createMockMeetings(deps: MockMeetingsDeps): MockMeetingsApi {
  const { viewer, now, wait, guard } = deps;
  let all: Meeting[] = deps.data;
  let queue: QueueItem[] = deps.queue.map((entry) => ({
    entry: entry.state === "waiting" ? { ...entry, reason: null } : entry,
    waitsFor: entry.state === "waiting" ? entry.reason : null,
    text: "",
  }));
  let google: GoogleMeetStatus = SIGNED_OUT;
  let queued = 0;

  const iso = () => new Date(now()).toISOString();
  const view = (m: Meeting): MeetingView => meetingViewOf(m, now());
  /** One of the viewer's meetings. Another person's is not found, as one that does not exist. */
  const find = (id: MeetingId): Meeting => {
    const found = all.find((m) => m.id === id && same(m.owner, viewer));
    if (!found) throw new DecisionsError({ code: "not_found", message: `There is no meeting ${id}.` });
    return found;
  };
  const store = (m: Meeting) => {
    all = all.map((x) => (x.id === m.id ? m : x));
    deps.emit({ subject: "meeting", seq: deps.nextSeq(), at: iso(), meeting: m.id });
  };
  const desktopOnly = (what: string) => {
    if (deps.mode !== "app") throw new DecisionsError({ code: "not_allowed", message: `${what} is only in the PR Status app.` });
  };
  /** Why a waiting meeting waits, as the runner would say it now. */
  const waitingReason = (item: QueueItem): string | null => {
    const runner = deps.runner();
    if (!runner.enabled) return MOCK_QUEUE_RUNNER_OFF;
    if (!runner.draftMeetings) return MOCK_QUEUE_SWITCH_OFF;
    if (item.entry.needsApproval) return MOCK_QUEUE_PRESS_DRAFT_IT;
    return item.waitsFor;
  };
  const entryNow = (item: QueueItem): MeetingQueueEntry =>
    item.entry.state === "waiting" ? { ...item.entry, reason: waitingReason(item) } : item.entry;

  /** The record a confirmation files, as the viewer, through the mock's rules. */
  const fileRecord = async (meeting: MeetingId, draft: string, filing: DraftFiling): Promise<{ record: RecordRef; decision: DecisionView | null }> => {
    const key = `meeting:${meeting}:${draft}`;
    switch (filing.kind) {
      case "decision": {
        if (filing.filing.visibility !== "team") {
          throw invalid([{ field: "filing.filing.visibility", message: "A decision confirmed from a meeting is filed for the team." }]);
        }
        const decision = deps.fileDecision(filing.filing);
        return { record: { kind: "decision", id: decision.decision.id }, decision };
      }
      case "expectation": {
        const filed = await deps.fileExpectation({ key, expectation: filing.filing });
        return { record: { kind: "expectation", id: filed.expectation.expectation.id }, decision: null };
      }
      case "question": {
        const filed = await deps.fileQuestion({ key, question: filing.filing });
        return { record: { kind: "question", id: filed.question.question.id }, decision: null };
      }
    }
  };

  const api: MockMeetingsApi = {
    async meetings(query): Promise<Page<MeetingView>> {
      await wait();
      guard();
      const show = query.show ?? "open";
      const rows = all
        .filter((m) => same(m.owner, viewer))
        .sort((a, b) => meetingNumber(b.id) - meetingNumber(a.id))
        .map(view)
        .filter((v) => show === "all" || v.newDrafts > 0);
      const offset = Number(query.cursor ?? 0) || 0;
      const size = Math.max(1, Math.min(200, query.limit ?? 50));
      return { items: rows.slice(offset, offset + size), nextCursor: offset + size < rows.length ? String(offset + size) : null };
    },

    async meeting(id) {
      await wait();
      guard();
      return view(find(id));
    },

    async editMeetingDraft(id, draft, request) {
      await wait();
      guard();
      const next = editDraft(find(id), draft, request.expectedVersion, request.proposal, now());
      store(next);
      return view(next);
    },

    async confirmMeetingDraft(id, draft, request) {
      await wait();
      guard();
      // Core's checks first: the version, the draft, and the filing it makes.
      const filing = filingFor(find(id), draft, request.expectedVersion, request.filing);
      const { record, decision } = await fileRecord(id, draft, filing);
      const next = confirmDraft(find(id), draft, request.expectedVersion, record, now());
      store(next);
      return { meeting: view(next), record, decision };
    },

    async discardMeetingDraft(id, draft, request) {
      await wait();
      guard();
      const next = discardDraft(find(id), draft, request.expectedVersion, now());
      store(next);
      return view(next);
    },

    async bringInMeeting(request: BringInMeetingRequest) {
      await wait();
      desktopOnly("Bringing in a meeting");
      const runner = deps.runner();
      if (!runner.enabled || !runner.draftMeetings) throw new DecisionsError({ code: "not_allowed", message: MOCK_BRING_IN_OFF });
      const problems: Problem[] = [];
      const title = request.title.trim();
      if (!title) problems.push({ field: "title", message: "The title is empty." });
      else if (title.includes("\n")) problems.push({ field: "title", message: "The title must be one line." });
      else if ([...title].length > MAX_MEETING_TITLE_CHARS) {
        problems.push({ field: "title", message: `The title is ${[...title].length} characters long; the most is ${MAX_MEETING_TITLE_CHARS}.` });
      }
      const length = [...request.text].length;
      if (!request.text.trim()) problems.push({ field: "text", message: "Paste the meeting's transcript or notes." });
      else if (length > MAX_MEETING_TEXT_CHARS) problems.push({ field: "text", message: `The text is ${length} characters long; the most is ${MAX_MEETING_TEXT_CHARS}.` });
      if (Number.isNaN(Date.parse(request.heldAt))) problems.push({ field: "heldAt", message: "Give the date and time the meeting was held." });
      if (problems.length) throw invalid(problems);
      const arrived = now();
      const entry: MeetingQueueEntry = {
        id: `mq_new${++queued}`,
        title,
        heldAt: new Date(request.heldAt).toISOString(),
        source: "pasted",
        chars: length,
        arrivedAt: new Date(arrived).toISOString(),
        state: "waiting",
        needsApproval: false,
        reason: null,
        forgetAt: new Date(arrived + DAY).toISOString(),
      };
      queue = [{ entry, waitsFor: null, text: request.text }, ...queue];
      if (deps.simulateRunner) {
        // A moment later the runner takes it, and a little after that its drafts reach the register.
        setTimeout(() => {
          queue = queue.map((q) => (q.entry.id === entry.id ? { ...q, entry: { ...q.entry, state: "drafting" } } : q));
          setTimeout(() => api.finishDrafting(entry.id), 5000);
        }, 1500);
      }
      return entryNow(queue[0]);
    },

    async meetingQueue() {
      await wait();
      desktopOnly("Meetings on this computer");
      return queue.map(entryNow);
    },

    async draftMeeting(id) {
      await wait();
      desktopOnly("Meetings on this computer");
      const runner = deps.runner();
      if (!runner.enabled) throw new DecisionsError({ code: "not_allowed", message: MOCK_QUEUE_RUNNER_OFF });
      if (!runner.draftMeetings) throw new DecisionsError({ code: "not_allowed", message: MOCK_QUEUE_SWITCH_OFF });
      const item = queue.find((q) => q.entry.id === id);
      if (!item) throw new DecisionsError({ code: "not_found", message: "That meeting's text is no longer on this computer." });
      if (item.entry.state !== "waiting") throw new DecisionsError({ code: "invalid_transition", message: "That meeting is being drafted already, or its drafting failed." });
      queue = queue.map((q) => (q.entry.id === id ? { ...q, entry: { ...q.entry, needsApproval: false } } : q));
      return entryNow(queue.find((q) => q.entry.id === id)!);
    },

    async forgetMeeting(id) {
      await wait();
      desktopOnly("Meetings on this computer");
      if (!queue.some((q) => q.entry.id === id)) throw new DecisionsError({ code: "not_found", message: "That meeting's text is no longer on this computer." });
      queue = queue.filter((q) => q.entry.id !== id);
    },

    async google() {
      await wait();
      desktopOnly("Reading Google Meet");
      return google;
    },

    async googleSignIn() {
      await wait();
      desktopOnly("Reading Google Meet");
      google = { ...google, state: "signedIn", email: MOCK_GOOGLE_EMAIL, notes: true, message: null, signInKept: true };
      return google;
    },

    async googleSignOut() {
      await wait();
      desktopOnly("Reading Google Meet");
      google = { ...google, state: "signedOut", email: null, notes: false, lastReadAt: null, message: null, signInKept: false };
      return google;
    },

    async setGoogleReading(settings) {
      await wait();
      desktopOnly("Reading Google Meet");
      const problems: Problem[] = [];
      settings.series.forEach((code, index) => {
        if (!MEET_CODE.test(code)) problems.push({ field: `series[${index}]`, message: `"${code}" is not a Google Meet code, such as abc-mnop-xyz.` });
      });
      if (problems.length) throw invalid(problems);
      google = { ...google, reading: { organized: settings.organized, series: [...new Set(settings.series)] } };
      return google;
    },

    simulateMeetingChange(id, notify = true) {
      const m = all.find((x) => x.id === id);
      if (!m) return;
      const next = { ...m, version: m.version + 1, updatedAt: iso() };
      all = all.map((x) => (x.id === id ? next : x));
      if (notify) deps.emit({ subject: "meeting", seq: deps.nextSeq(), at: iso(), meeting: id });
    },

    finishDrafting(id) {
      const item = queue.find((q) => q.entry.id === id);
      if (!item) return;
      queue = queue.filter((q) => q.entry.id !== id);
      // The made-up drafting: the first line of the text, as an expectation that names nobody yet.
      const first = item.text.trim().split("\n")[0]?.trim().slice(0, 200) ?? "";
      const drafts: NewMeetingDraft[] = first
        ? [
            {
              proposal: { kind: "expectation", text: first, detail: "", who: null, whoNamed: "", due: null, options: [], project: null },
              quote: first,
              saidBy: "",
            },
          ]
        : [];
      const id2 = `M-${Math.max(0, ...all.map((m) => meetingNumber(m.id))) + 1}`;
      const meeting = meetingFromFiling(
        {
          title: item.entry.title,
          heldAt: item.entry.heldAt,
          source: item.entry.source,
          notes: "This is made-up drafting: the first line of the text became one draft.",
          skipped: 0,
          drafts,
        },
        id2,
        viewer,
        now(),
      );
      all = [...all, meeting];
      deps.emit({ subject: "meeting", seq: deps.nextSeq(), at: iso(), meeting: id2 });
    },
  };
  return api;
}
