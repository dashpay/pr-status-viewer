// An in-memory stand-in for the decisions backend, used in a plain browser
// (`npm run dev`) and in tests. It applies every change in memory, so each
// flow can be clicked through: decide, confirm, defer, comment, file, the
// inbox, settings. Its rules come from `engine.ts`, a rough copy of core's.
// Expectations and teams are in `expectations.ts`, on `expectationEngine.ts`;
// questions are in `questions.ts`, on `questionEngine.ts`; the roadmap is in
// `roadmap.ts`, on `roadmapEngine.ts`; meetings are in `meetings.ts`, on
// `meetingEngine.ts`. Each loads when first asked for, so that the mock's copy
// of their rules stays out of the app's main chunk.

import type { DecisionsApi, DecisionsFeatures, Unsubscribe } from "../api";
import { DecisionsError, SIGN_IN_PATH } from "../api";
import type {
  Action,
  ActionView,
  Answer,
  DecideTogetherResponse,
  Decision,
  DecisionId,
  DecisionView,
  DecisionsChange,
  DecisionsConnection,
  Device,
  Event,
  EventKind,
  FieldChange,
  Grading,
  InboxDraft,
  Login,
  NewDecision,
  OptionEffort,
  OptionId,
  Person,
  Problem,
  QuestionMove,
  QuestionView,
  RunnerSettings,
  Status,
  OtherComputerChoice,
  T3ProjectChoice,
  TaskedThread,
  TogetherStep,
} from "../types";
import { MOCK_ADDRESS, MOCK_COMPUTER, MOCK_STANDARD_MODEL, MOCK_TOP_MODEL, MOCK_VIEWER, mockData, type MockData } from "./data";
import { isGradingCancelled } from "../lib/text";
import { moveWarnings } from "./moving";
import { answersFor, isOpenExpectation, partyText } from "../lib/expectationText";
import { actionsFrom, compareViews, freesMost, isOpenStatus, neededGrading, planFor, planSummary, viewOf, describe } from "./engine";
import { answeredBy, applyStep, finalOf, names, parties, Refusal, settle, waitsOn } from "./togetherEngine";
import type { MockExpectationsApi } from "./expectations";
import type { MockMeetingsApi } from "./meetings";
import type { MockQuestionsApi } from "./questions";
import type { MockNudges } from "./nudges";
import type { MockRoadmapApi } from "./roadmap";
import type { MockRunsApi } from "./roadmapRuns";

export type MockDecisionsState = "signedOut" | "unreachable" | "empty" | "loading";

export interface MockDecisionsOptions {
  /** Milliseconds each call takes. 0 in tests. Default 150. */
  latencyMs?: number;
  /** The clock the made-up data is built around, read again at every call. Default: now. */
  now?: number;
  /** `app`: the desktop app's backend (local decisions, the runner). `web`: the decisions service's own page. */
  mode?: "app" | "web";
  /** Start in one of these states (`?decisionsState=` in a browser). */
  state?: MockDecisionsState;
  /** Pretend a computer carries out confirmed actions a moment later. Default: when `latencyMs` is above 0. */
  simulateRunner?: boolean;
  /** Whether T3 Code is installed on the mock's computer. Default: it is. */
  t3Installed?: boolean;
  /**
   * T3 Code on another computer, as "Task an agent" sees it: `true` for
   * `MOCK_OTHER_COMPUTER`, or one given whole. Default: none is connected
   * with a sign-in that can start threads.
   */
  otherComputer?: boolean | OtherComputerChoice;
}

export interface MockDecisionsApi extends DecisionsApi, Pick<MockExpectationsApi, "simulateExpectationMove"> {
  /** The roadmap's own mock, for what a test does that no screen can: another person's edit, an app's report, the machine's join, the end of a grouping run. */
  roadmapMock(): Promise<MockRoadmapApi>;
  /** The meetings' own mock, for what a test does that no screen can: a change made in another window, the runner finishing a draft. */
  meetingsMock(): Promise<MockMeetingsApi>;
  /** The mock of runs of roadmap jobs ("What's left?"), for what a test does that no screen can: a computer taking a run, answering it, failing it. */
  roadmapRunsMock(): Promise<MockRunsApi>;
  /** Someone else moves on a question: its version goes up by one. `notify: false` holds back the change event. */
  simulateQuestionMove(id: string, notify?: boolean): void;
  /** Someone else makes this move on a question, as the service would record it. */
  /** One step of deciding with colleagues, made by another made-up person. */
  decideTogetherAs(who: Login, id: DecisionId, step: TogetherStep): DecideTogetherResponse;
  /** A grading arrives that picks `option`. */
  gradeAs(id: DecisionId, option: OptionId): DecisionView;
  moveQuestionAs(who: string, id: string, move: QuestionMove): Promise<QuestionView>;
  /**
   * Someone else changes the decision: its version goes up by one, as on the
   * service. `notify: false` holds back the change event, as a stream that
   * has not caught up yet.
   */
  simulateEdit(id: DecisionId, notify?: boolean): void;
}

export const MOCK_QUEUED_REASON = "dashpay/platform has 5 open pull requests of yours.";
export const MOCK_BAD_TOKEN = "bad-token";

const APP_FEATURES: DecisionsFeatures = {
  local: true,
  followUp: true,
  runner: true,
  connectionSettings: true,
  expectations: true,
  questions: true,
  prepareQuestion: true,
  taskExpectation: true,
  roadmap: true,
  groupRoadmap: true,
  meetings: true,
  bringInMeeting: true,
};
const WEB_FEATURES: DecisionsFeatures = {
  local: false,
  followUp: false,
  runner: false,
  connectionSettings: false,
  expectations: true,
  questions: true,
  prepareQuestion: false,
  taskExpectation: false,
  roadmap: true,
  groupRoadmap: false,
  meetings: true,
  bringInMeeting: false,
};

/** T3 Code's projects on the mock's computer, in its order. One has no known repository. */
export const MOCK_T3_PROJECTS: readonly T3ProjectChoice[] = [
  { root: "/Users/sam/src/platform", repo: "dashpay/platform" },
  { root: "/Users/sam/src/pr-status-viewer", repo: "dashpay/pr-status-viewer" },
  { root: "/Users/sam/src/scratch", repo: null },
];

/** The T3 Code on another computer in the mock, when `otherComputer` asks for one: connected with a sign-in that can start threads. */
export const MOCK_OTHER_COMPUTER: OtherComputerChoice = {
  label: "Sam's Mac Studio",
  projects: [
    { id: "7c1d2e3f-0000-4000-8000-000000000001", title: "platform", root: "/Users/sam/src/platform", repo: "dashpay/platform" },
    { id: "7c1d2e3f-0000-4000-8000-000000000002", title: "infra", root: "/Users/sam/src/infra", repo: "dashpay/infra" },
  ],
  message: null,
};

/** Why "Group now" cannot run: the runner's own sentences (`runner/grouping.rs`). */
export const MOCK_GROUP_RUNNER_OFF =
  "Turn on \"This computer carries out decisions\" in the Decisions settings to group the roadmap on this computer.";
export const MOCK_GROUP_SWITCH_OFF = "Turn on \"Group the roadmap on this computer\" in the Decisions settings to group the roadmap here.";
/** How long a made-up grouping run takes in a browser, so the screen can be seen changing. */
const MOCK_GROUPING_MS = 4000;

const fail = (code: DecisionsError["code"], message: string, extra: Partial<DecisionsError> = {}) =>
  new DecisionsError({ code, message, ...extra });

const same = (a: string | null | undefined, b: string | null | undefined) =>
  a != null && b != null && a.toLowerCase() === b.toLowerCase();

/** The problems core's `validate_filing` would find, with its field names. */
export function filingProblems(filing: NewDecision): Problem[] {
  const problems: Problem[] = [];
  const add = (field: string, message: string) => problems.push({ field, message });
  const question = filing.question.trim();
  if (!question) add("question", "The question is empty.");
  else if (!question.endsWith("?")) add("question", "The question must end in a question mark.");
  if (!filing.whyItMatters.trim()) add("whyItMatters", "\"Why it matters\" is empty.");
  if (!filing.decider) add("decider", "There is no decider. Name the one person whose call this is.");
  if (filing.options.length < 2) {
    add("options", `A decision needs at least 2 options; this has ${filing.options.length}. "Do nothing" and "decide later" count.`);
  }
  filing.options.forEach((o, i) => {
    if (filing.options.slice(0, i).some((e) => same(e.id, o.id))) add(`options[${i}].id`, `Two options have the id ${o.id}.`);
    if (!o.title.trim()) add(`options[${i}].title`, "The option's title is empty.");
    if (!o.whatItMeans.trim()) add(`options[${i}].whatItMeans`, "\"What it means\" is empty.");
    if (!o.whatHappensNext.trim()) add(`options[${i}].whatHappensNext`, "\"What happens next\" is empty.");
  });
  if (filing.authorPick) {
    if (!filing.options.some((o) => o.id === filing.authorPick!.option)) {
      add("authorPick.option", `The author's pick names option ${filing.authorPick.option}, which does not exist.`);
    }
    if (!filing.authorPick.reason.trim()) add("authorPick.reason", "The reason for the author's pick is empty.");
  }
  filing.links.forEach((l, i) => {
    const t = l.target;
    if ((t.kind === "pullRequest" || t.kind === "issue" || t.kind === "epic") && t.number < 1) {
      add(`links[${i}].target.number`, "Issue and pull request numbers start at 1.");
    }
    if (t.kind === "decision") {
      const other = t.decision.startsWith("L-") ? "local" : t.decision.startsWith("S-") ? "restricted" : "team";
      if ((filing.visibility === "team" && other !== "team") || (filing.visibility === "restricted" && other === "local")) {
        add(`links[${i}].target.decision`, `A ${filing.visibility} decision cannot name the ${other} decision ${t.decision}.`);
      }
    }
  });
  return problems;
}

export function createMockDecisionsApi(options: MockDecisionsOptions = {}): MockDecisionsApi {
  const latency = options.latencyMs ?? 150;
  const mode = options.mode ?? "app";
  const state = options.state;
  const start = options.now ?? Date.now();
  const simulateRunner = options.simulateRunner ?? latency > 0;
  const data: MockData =
    state === "empty"
      ? { ...mockData(start), decisions: [], actions: [], events: [], drafts: [] }
      : mockData(start);

  let decisions: Decision[] = data.decisions.filter((d) => mode === "app" || !d.id.startsWith("L-"));
  let actions: Action[] = data.actions;
  let events: Event[] = data.events.filter((e) => mode === "app" || !e.decision.startsWith("L-"));
  let drafts: InboxDraft[] = data.drafts;
  let people: Person[] = data.people;
  let devices: Device[] = data.devices;
  const queued = new Map<string, string>([["a_5", MOCK_QUEUED_REASON]]);
  const filedKeys = new Map<string, DecisionId>();
  let seq = 100;
  let actionNo = 100;
  let eventNo = 1000;
  let runner: RunnerSettings = { enabled: false, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false };
  /** The threads started for expectations the viewer tasked an agent with, newest first, and how many today. */
  const tasked = new Map<string, TaskedThread[]>();
  let taskedToday = 0;
  const t3Installed = options.t3Installed ?? true;
  const otherComputer: OtherComputerChoice | null =
    options.otherComputer === true ? MOCK_OTHER_COMPUTER : options.otherComputer ? options.otherComputer : null;
  let connection: DecisionsConnection =
    state === "signedOut"
      ? { address: MOCK_ADDRESS, state: "signedOut", login: null, message: "The service did not accept this computer's token. Sign in again." }
      : state === "unreachable"
        ? { address: MOCK_ADDRESS, state: "unreachable", login: null, message: "The service did not answer. Check the address and your connection." }
        : { address: MOCK_ADDRESS, state: "connected", login: MOCK_VIEWER, message: null };
  const listeners = new Set<(change: DecisionsChange) => void>();

  const now = () => (options.now != null ? options.now : Date.now());
  const iso = () => new Date(now()).toISOString();
  const wait = async () => {
    if (state === "loading") await new Promise<never>(() => undefined);
    if (latency > 0) await new Promise<void>((r) => setTimeout(r, latency));
  };

  /** The team's service answers in the app only while connected; the web page has nothing else. */
  const serviceUp = () => connection.state === "connected";
  const serviceError = () =>
    connection.state === "unreachable"
      ? fail("unavailable", "The decisions service could not be reached. Check your connection and try again.")
      : fail("unauthorized", "You are signed out. Sign in to see the team's decisions.");
  /** Throws on the web page while the service refuses; the app still has its local store. */
  const guardWeb = () => {
    if (mode === "web" && !serviceUp()) throw serviceError();
  };
  const guardService = () => {
    if (!serviceUp()) throw serviceError();
  };
  const reachable = (d: Pick<Decision, "id">) => d.id.startsWith("L-") || serviceUp();

  const views = () => decisions.filter(reachable).map((d) => viewOf(d, decisions, now()));
  const view = (d: Decision) => viewOf(d, decisions, now());
  const find = (id: DecisionId) => {
    const d = decisions.find((x) => x.id === id);
    if (!d || !reachable(d)) {
      if (d && !serviceUp()) throw serviceError();
      throw fail("not_found", `There is no decision ${id}.`);
    }
    return d;
  };
  const emit = (change: DecisionsChange) => {
    for (const cb of listeners) cb(change);
  };
  const changed = (d: Decision, change: Extract<DecisionsChange, { subject: "decision" }>["change"]) =>
    emit({ subject: "decision", seq: ++seq, at: iso(), decision: d.id, version: d.version, change });
  const store = (d: Decision) => {
    decisions = decisions.map((x) => (x.id === d.id ? d : x));
    return d;
  };
  const checkVersion = (d: Decision, expected: number) => {
    if (d.version !== expected) {
      throw fail("version_conflict", `The decision has changed since it was read: it is at version ${d.version}, not ${expected}.`, {
        currentVersion: d.version,
      });
    }
  };
  const isDecider = (d: Decision) => same(d.decider, MOCK_VIEWER);
  const requireDecider = (d: Decision) => {
    if (!isDecider(d)) throw fail("not_the_decider", `Only the decider, ${d.decider}, may do this.`);
  };
  const requireNext = (d: Decision, to: Status["state"]) => {
    if (!view(d).nextStatuses.includes(to)) {
      throw fail("invalid_transition", `A decision in status "${d.status.state}" cannot move to "${to}".`);
    }
  };
  /**
   * The decisions with a grading asked for that has not arrived, and who
   * asked last: the mock's waiting jobs, each for its asker's computers.
   * The made-up history's requests count too.
   */
  const gradingsAskedFor = new Map<DecisionId, Login>();
  for (const e of events) {
    if (e.kind === "gradingRequested") gradingsAskedFor.set(e.decision, e.who.login);
    if (e.kind === "graded" || isGradingCancelled(e)) gradingsAskedFor.delete(e.decision);
  }
  const bump = (d: Decision, patch: Partial<Decision>): Decision => {
    const before = decisions.find((x) => x.id === d.id) ?? d;
    const next = store(settle(before, { ...d, ...patch, version: d.version + 1, updatedAt: iso() }, iso()));
    if (before.together?.overrideAsked && !next.together?.overrideAsked) {
      record(d.id, "updated", "The override that was asked for no longer holds, because what it rested on changed. It was dropped, with what people said to it.", {
        overrideDropped: true,
      });
    }
    return next;
  };
  /** Core's `check_close_reason`. */
  const requireReason = (d: Decision, reason: string | null | undefined) => {
    if (!d.together || reason?.trim()) return;
    const message = `Say why: it is decided together with ${names(parties(d).slice(1))}, and they will read it.`;
    throw fail("invalid_input", message, { problems: [{ field: "reason", message }] });
  };
  /** One step of deciding with colleagues, by `who`: the viewer, or another made-up person through `decideTogetherAs`. */
  const takeStep = (who: Login, id: DecisionId, expected: number, step: TogetherStep): DecideTogetherResponse => {
    const d = find(id);
    checkVersion(d, expected);
    const stale = view(d).stale;
    try {
      const applied = applyStep(d, step, who, people, stale, iso());
      if (step.step !== "makeFinal") {
        const next = bump(d, applied);
        const said = "note" in step && step.note?.trim() ? ` ${step.note.trim()}` : "";
        const summary = {
          involve: () => `Involved ${(step as { login: Login }).login} in the decision.`,
          remove: () => `Took ${(step as { login: Login }).login} out of the decision.`,
          choose: () => `Chose ${describe((step as { answer: Answer }).answer, next)}.${said}`,
          askOverride: () => {
            const asked = step as { option: string; reason: string };
            return `Asked for an override, to make ${describe({ kind: "option", option: asked.option }, next)} final. ${asked.reason.trim()}`;
          },
          answerOverride: () => `${(step as { agrees: boolean }).agrees ? "Agreed to" : "Refused"} the override.${said}`,
        }[step.step]();
        record(id, "updated", summary, { together: step }, who);
        changed(next, "edited");
        return { decision: view(next), actions: [], summary: null };
      }
      const answer = finalOf(d, who, stale);
      const note = step.note?.trim() || null;
      const planned = planFor(d, answer, note, decisions);
      const next = bump(d, { status: { state: "decided" }, outcome: { answer, note, decidedBy: who, decidedAt: iso() } });
      const created = actionsFrom(planned, id, () => `a_${++actionNo}`, iso());
      actions = [...actions, ...created];
      record(id, "decided", `Made the final decision: ${describe(answer, next)}. Decided by ${answeredBy(next)}.`, { note }, who);
      changed(next, "decided");
      return { decision: view(next), actions: created, summary: planSummary(planned, answer) };
    } catch (e) {
      if (e instanceof Refusal) {
        throw fail(e.code, e.message, e.field ? { problems: [{ field: e.field, message: e.message }] } : {});
      }
      throw e;
    }
  };
  const record = (decision: DecisionId, kind: EventKind, summary: string, detail: unknown = null, who: Login = MOCK_VIEWER): Event => {
    const e: Event = { id: `e${++eventNo}`, decision, who: { login: who, thread: null }, at: iso(), kind, summary, detail };
    events = [...events, e];
    return e;
  };
  /** The service numbers team (`D-`) and restricted (`S-`) decisions in one row, a computer its own (`L-`) in another. */
  const nextId = (prefix: "D-" | "S-" | "L-") =>
    `${prefix}${Math.max(0, ...decisions.filter((d) => d.id.startsWith("L-") === (prefix === "L-")).map((d) => Number(d.id.slice(2)))) + 1}`;
  const actionViews = (id: DecisionId): ActionView[] =>
    actions.filter((a) => a.decision === id).map((action) => ({
      action,
      queuedReason: action.state.state === "planned" ? (queued.get(action.id) ?? null) : null,
    }));
  const page = <T>(items: T[], cursor: string | null | undefined, limit: number | null | undefined) => {
    const offset = Number(cursor ?? 0) || 0;
    const size = Math.max(1, Math.min(200, limit ?? 50));
    const slice = items.slice(offset, offset + size);
    return { items: slice, nextCursor: offset + size < items.length ? String(offset + size) : null };
  };
  const words = (hay: string, text: string | null | undefined) => {
    const q = (text ?? "").trim().toLowerCase();
    return !q || q.split(/\s+/).every((w) => hay.toLowerCase().includes(w));
  };

  /** Pretends this computer takes confirmed actions and runs them. */
  const runLater = (id: DecisionId) => {
    if (!simulateRunner) return;
    const touch = (fn: (a: Action) => Action) => {
      actions = actions.map((a) => (a.decision === id && a.state.state === "planned" && !queued.has(a.id) ? fn(a) : a));
      const d = decisions.find((x) => x.id === id);
      if (d) changed(d, "actionsChanged");
    };
    setTimeout(() => {
      touch((a) => ({
        ...a,
        attempts: a.attempts + 1,
        updatedAt: iso(),
        state: { state: "claimed", claim: { device: "mac-studio", computer: MOCK_COMPUTER, claimedAt: iso(), expiresAt: new Date(now() + 600_000).toISOString() } },
      }));
      setTimeout(() => {
        actions = actions.map((a) => {
          if (a.decision !== id || a.state.state !== "claimed") return a;
          const result: Action["state"] =
            a.kind.kind === "startThread"
              ? { state: "done", result: { kind: "threadStarted", thread: `thr_${a.id}` }, at: iso() }
              : a.kind.kind === "comment"
                ? { state: "done", result: { kind: "commented", url: `https://github.com/${a.kind.repo}/pull/${a.kind.number}#issuecomment-1` }, at: iso() }
                : a.kind.kind === "answerCard"
                  ? { state: "done", result: { kind: "answered" }, at: iso() }
                  : a.kind.kind === "releaseDecision"
                    ? { state: "done", result: { kind: "released" }, at: iso() }
                    : { state: "done", result: { kind: "sent" }, at: iso() };
          return { ...a, state: result, updatedAt: iso() };
        });
        const d = decisions.find((x) => x.id === id);
        if (d) changed(d, "actionsChanged");
      }, 2500);
    }, 1500);
  };

  const applyChange = (d: Decision, change: FieldChange): Decision => {
    switch (change.field) {
      case "question":
        return { ...d, question: change.value.trim() };
      case "whyItMatters":
        return { ...d, whyItMatters: change.value.trim() };
      case "decider":
        return { ...d, decider: change.value };
      case "project":
        return { ...d, project: change.value };
      case "area":
        return { ...d, area: change.value };
      case "cannotBeUndone":
        return { ...d, cannotBeUndone: change.value };
      case "gradingDepth":
        return { ...d, gradingDepth: change.value };
      case "authorPick":
        return { ...d, authorPick: change.value };
      case "linkedDecisions":
        return { ...d, linkedDecisions: change.value };
      case "readAt":
        return { ...d, readAt: change.value };
      case "dueAt":
        return { ...d, dueAt: change.value };
      case "level":
        return {
          ...d,
          importance: { ...d.importance, overridden: change.value ? { level: change.value, by: MOCK_VIEWER, at: iso() } : null },
        };
    }
  };

  const fileDecision = (filing: NewDecision): Decision => {
    const problems = filingProblems(filing);
    if (problems.length) {
      throw fail("invalid_input", problems.length === 1 ? `${problems[0].field}: ${problems[0].message}` : `${problems.length} things need fixing. The first: ${problems[0].field}: ${problems[0].message}`, { problems });
    }
    const local = filing.visibility === "local";
    if (local && mode !== "app") throw fail("invalid_input", "A local decision is kept only on its decider's computer.");
    if (!local) guardService();
    const id = nextId(local ? "L-" : filing.visibility === "restricted" ? "S-" : "D-");
    const d: Decision = {
      id,
      question: filing.question.trim(),
      whyItMatters: filing.whyItMatters.trim(),
      decider: filing.decider!,
      filedBy: { login: MOCK_VIEWER, thread: null },
      project: filing.project,
      area: filing.area,
      importance: { level: "low", overridden: null },
      cannotBeUndone: filing.cannotBeUndone,
      gradingDepth: filing.gradingDepth,
      options: filing.options.map((o) => ({ ...o, source: "filer" })),
      authorPick: filing.authorPick,
      links: filing.links.map((l, i) => ({ ...l, id: String(i + 1), addedBy: MOCK_VIEWER })),
      linkedDecisions: filing.linkedDecisions,
      readAt: filing.readAt,
      dueAt: filing.dueAt,
      visibility: filing.visibility,
      // It goes to its decider as filed; nothing grades it until someone asks.
      status: { state: "needsYou" },
      outcome: null,
      grading: null,
      version: 1,
      createdAt: iso(),
      updatedAt: iso(),
    };
    decisions = [...decisions, d];
    events = [...events, { id: `e${++eventNo}`, decision: id, who: { login: MOCK_VIEWER, thread: null }, at: iso(), kind: "filed", summary: `Filed the decision for ${d.decider} to answer.`, detail: null }];
    changed(d, "filed");
    return d;
  };

  // Expectations and teams: the team's service only, so nothing of them
  // answers while it is away. Made on first use, around the same clock as
  // the rest of the made-up data.
  let expectations: MockExpectationsApi | null = null;
  let expectationsLoading: Promise<MockExpectationsApi> | null = null;
  const expectationsMock = (): Promise<MockExpectationsApi> => {
    expectationsLoading ??= import("./expectations").then(({ createMockExpectations, mockExpectationData }) => {
      expectations = createMockExpectations({
        data: state === "empty" ? { expectations: [], teams: [] } : mockExpectationData(start, MOCK_VIEWER),
        viewer: MOCK_VIEWER,
        now,
        wait,
        guard: guardService,
        people: () => people,
        decisionExists: (id) => decisions.some((d) => d.id === id),
        keyFiledADecision: (key) => filedKeys.has(key),
        nextSeq: () => ++seq,
        emit,
      });
      return expectations;
    });
    return expectationsLoading;
  };

  // Questions: the team's service only, as expectations are. Made on first use.
  let questionsLoading: Promise<MockQuestionsApi> | null = null;
  const questionsMock = (): Promise<MockQuestionsApi> => {
    questionsLoading ??= import("./questions").then(({ createMockQuestions, mockQuestionData }) => {
      return createMockQuestions({
        data: state === "empty" ? [] : mockQuestionData(start, MOCK_VIEWER),
        viewer: MOCK_VIEWER,
        now,
        wait,
        guard: guardService,
        people: () => people,
        // The teams as Settings has them now.
        teams: async () => (await expectationsMock()).teams(),
        decisionExists: (id) => decisions.some((d) => d.id === id),
        keyFiledSomethingElse: (key) => filedKeys.has(key),
        nextSeq: () => ++seq,
        emit,
      });
    });
    return questionsLoading;
  };
  // The roadmap: the team's service only too. Made on first use. What is in
  // an epic's way is worked out from this mock's own decisions, questions
  // and expectations, as they are when it is asked.
  let roadmapLoading: Promise<MockRoadmapApi> | null = null;
  const roadmapMock = (): Promise<MockRoadmapApi> => {
    roadmapLoading ??= import("./roadmap").then(({ createMockRoadmap, mockRoadmapData }) =>
      createMockRoadmap({
        data: state === "empty" ? { categories: [], epics: [] } : mockRoadmapData(start, MOCK_VIEWER),
        viewer: MOCK_VIEWER,
        now,
        wait,
        guard: guardService,
        decisions: () => decisions,
        questions: async () => (await (await questionsMock()).questions({ show: "all", limit: 200 })).items.map((v) => v.question),
        expectations: async () => (await (await expectationsMock()).expectations({ show: "all", limit: 200 })).items.map((v) => v.expectation),
        keyFiledSomethingElse: (key) => filedKeys.has(key),
        nextSeq: () => ++seq,
        emit,
      }),
    );
    return roadmapLoading;
  };
  // Slack nudges: the viewer's own settings, in the team's service only.
  // Made on first use. The made-up service sends Slack messages, and the
  // viewer turned nudges on three days ago, unless the data is empty.
  let nudgesLoading: Promise<MockNudges> | null = null;
  const nudgesMock = (): Promise<MockNudges> => {
    nudgesLoading ??= import("./nudges").then(({ createMockNudges }) =>
      createMockNudges({ viewer: MOCK_VIEWER, now, wait, guard: guardService, delivery: true, linked: state !== "empty" }),
    );
    return nudgesLoading;
  };
  // Meetings: the team's service only, and only the viewer's own. This
  // computer's queue and Google Meet are the desktop app's. Made on first use.
  let meetingsLoading: Promise<MockMeetingsApi> | null = null;
  const meetingsMock = (): Promise<MockMeetingsApi> => {
    meetingsLoading ??= import("./meetings").then(({ createMockMeetings, mockMeetingData, mockQueueData }) =>
      createMockMeetings({
        data: state === "empty" ? [] : mockMeetingData(start, MOCK_VIEWER),
        queue: state === "empty" || mode !== "app" ? [] : mockQueueData(start),
        viewer: MOCK_VIEWER,
        mode,
        now,
        wait,
        guard: guardService,
        runner: () => runner,
        simulateRunner,
        fileDecision: (filing) => view(fileDecision(filing)),
        fileExpectation: async (request) => (await expectationsMock()).fileExpectation(request),
        fileQuestion: async (request) => (await questionsMock()).fileQuestion(request),
        nextSeq: () => ++seq,
        emit,
      }),
    );
    return meetingsLoading;
  };
  // Runs of roadmap jobs ("What's left?"): the team's service only, on the
  // roadmap's records and this mock's decisions, questions and
  // expectations. Made on first use.
  let runsLoading: Promise<MockRunsApi> | null = null;
  const runsMock = (): Promise<MockRunsApi> => {
    runsLoading ??= import("./roadmapRuns").then(({ createMockRoadmapRuns }) =>
      createMockRoadmapRuns({
        viewer: MOCK_VIEWER,
        mode,
        now,
        wait,
        guard: guardService,
        runner: () => runner,
        simulateRunner,
        seeded: state !== "empty",
        world: async () => {
          const view = await (await roadmapMock()).roadmap({ show: "all" });
          return {
            categories: view.categories.map((entry) => entry.category),
            epics: [...view.categories.flatMap((entry) => entry.epics), ...view.uncategorized].map((v) => v.epic),
            decisions,
            questions: (await (await questionsMock()).questions({ show: "all", limit: 200 })).items.map((v) => v.question),
            expectations: (await (await expectationsMock()).expectations({ show: "all", limit: 200 })).items.map((v) => v.expectation),
          };
        },
        nextSeq: () => ++seq,
        emit,
      }),
    );
    return runsLoading;
  };
  // The roadmap's module is fetched when the mock is made, not when the
  // Roadmap screen first asks, so the screen shows its rows without waiting
  // on a module load. It is still a chunk of its own, apart from this one.
  void roadmapMock();
  const move = (id: DecisionId, expected: number, to: Status, kind: EventKind, summary: string, deciderOnly = true) => {
    const d = find(id);
    checkVersion(d, expected);
    if (deciderOnly) requireDecider(d);
    requireNext(d, to.state);
    const next = bump(d, { status: to });
    record(id, kind, summary);
    changed(next, "statusChanged");
    return view(next);
  };

  const api: MockDecisionsApi = {
    kind: "mock",
    features: mode === "app" ? APP_FEATURES : WEB_FEATURES,
    signInUrl: mode === "web" ? SIGN_IN_PATH : null,

    async whoAmI() {
      await wait();
      guardWeb();
      return { login: MOCK_VIEWER, admin: true, device: mode === "app" ? devices[0] : null };
    },
    async needsMe() {
      await wait();
      guardWeb();
      return views()
        .filter((v) => v.decision.status.state === "needsYou" && waitsOn(v.decision).some((who) => same(who, MOCK_VIEWER)))
        .sort(compareViews);
    },
    async list(query) {
      await wait();
      guardWeb();
      const statuses = query.status ? query.status.split(",").map((s) => s.trim()).filter(Boolean) : null;
      const rows = views()
        .filter((v) => !query.decider || same(v.decision.decider, query.decider))
        .filter((v) => !query.waitsOn || waitsOn(v.decision).some((who) => same(who, query.waitsOn)))
        .filter((v) => !statuses || statuses.includes(v.decision.status.state))
        .filter((v) => !query.project || same(v.decision.project, query.project))
        .filter((v) => words(`${v.decision.question} ${v.decision.whyItMatters}`, query.text))
        .sort(
          query.order === "recent"
            ? (a, b) => Date.parse(b.decision.updatedAt) - Date.parse(a.decision.updatedAt)
            : query.order === "frees"
              ? freesMost
              : compareViews,
        );
      return page(rows, query.cursor, query.limit);
    },
    async read(id) {
      await wait();
      guardWeb();
      return view(find(id));
    },
    async find(query) {
      await wait();
      guardWeb();
      const includeClosed = query.includeClosed ?? true;
      return views()
        .filter((v) => includeClosed || isOpenStatus(v.decision.status))
        .filter((v) => !query.project || same(v.decision.project, query.project))
        .filter((v) => !query.decider || same(v.decision.decider, query.decider))
        .filter((v) => query.text.trim() !== "" && words(`${v.decision.question} ${v.decision.options.map((o) => o.title).join(" ")}`, query.text))
        .slice(0, query.limit ?? 5);
    },
    async file(request) {
      await wait();
      guardWeb();
      const known = filedKeys.get(request.key);
      if (known) return { decision: view(find(known)), alreadyExisted: true };
      const d = fileDecision(request.filing);
      filedKeys.set(request.key, d.id);
      return { decision: view(d), alreadyExisted: false };
    },
    async update(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, request.expectedVersion);
      if (!isOpenStatus(d.status)) throw fail("invalid_transition", `A decision in status "${d.status.state}" can no longer be changed this way.`);
      if (request.changes.some((c) => c.field === "decider" || c.field === "level")) requireDecider(d);
      if (d.together && request.changes.some((c) => c.field === "decider")) {
        throw fail("invalid_transition", "Colleagues are involved, so the decision cannot be handed to someone else. Involve them instead.");
      }
      let next = d;
      for (const change of request.changes) next = applyChange(next, change);
      next = bump(d, next);
      record(
        id,
        "updated",
        `Changed ${request.changes
          .map((c) =>
            c.field === "decider"
              ? "the decider"
              : c.field === "level"
                ? "the importance"
                : c.field === "gradingDepth"
                  ? "how much thought grading needs"
                  : `the ${c.field}`,
          )
          .join(" and ")}.`,
      );
      changed(next, "edited");
      return view(next);
    },
    async addOption(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, request.expectedVersion);
      const problems = filingProblems({ ...emptyFiling(), question: "x?", whyItMatters: "x", decider: "x", options: [...d.options, request.option] }).filter((p) =>
        p.field.startsWith(`options[${d.options.length}]`),
      );
      if (problems.length) throw fail("invalid_input", problems[0].message, { problems: problems.map((p) => ({ ...p, field: p.field.replace(/^options\[\d+\]/, "option") })) });
      const next = bump(d, { options: [...d.options, { ...request.option, source: same(d.filedBy.login, MOCK_VIEWER) ? "filer" : "person" }] });
      record(id, "optionsChanged", `Added option ${request.option.id}.`);
      changed(next, "edited");
      return view(next);
    },
    async editOption(id, option, request) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, request.expectedVersion);
      const existing = d.options.find((o) => o.id === option);
      if (!existing) throw fail("not_found", `The decision has no option ${option}.`);
      const next = bump(d, { options: d.options.map((o) => (o.id === option ? { ...request.option, source: existing.source } : o)) });
      record(id, "optionsChanged", `Edited option ${option}.`);
      changed(next, "edited");
      return view(next);
    },
    async removeOption(id, option, query) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, query.expectedVersion);
      if (!d.options.some((o) => o.id === option)) throw fail("not_found", `The decision has no option ${option}.`);
      if (d.options.length <= 2) throw fail("invalid_input", "A decision needs at least 2 options.", { problems: [{ field: "options", message: "A decision needs at least 2 options." }] });
      const next = bump(d, { options: d.options.filter((o) => o.id !== option) });
      record(id, "optionsChanged", `Removed option ${option}.`);
      changed(next, "edited");
      return view(next);
    },
    async addLink(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, request.expectedVersion);
      const t = request.link.target;
      if ((t.kind === "pullRequest" || t.kind === "issue" || t.kind === "epic") && t.number < 1) {
        throw fail("invalid_input", "Issue and pull request numbers start at 1.", { problems: [{ field: "link.target.number", message: "Issue and pull request numbers start at 1." }] });
      }
      if (t.kind === "decision" && d.visibility === "team" && t.decision.startsWith("L-")) {
        throw fail("invalid_input", `A team decision cannot name the local decision ${t.decision}.`, {
          problems: [{ field: "link.target.decision", message: `A team decision cannot name the local decision ${t.decision}.` }],
        });
      }
      const linkId = String(Math.max(0, ...d.links.map((l) => Number(l.id) || 0)) + 1);
      const next = bump(d, { links: [...d.links, { ...request.link, id: linkId, addedBy: MOCK_VIEWER }] });
      record(id, "linksChanged", "Added a link.");
      changed(next, "edited");
      return { decision: view(next), link: linkId };
    },
    async removeLink(id, link, query) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, query.expectedVersion);
      if (!d.links.some((l) => l.id === link)) throw fail("not_found", `The decision has no link ${link}.`);
      const next = bump(d, { links: d.links.filter((l) => l.id !== link) });
      record(id, "linksChanged", "Removed a link.");
      changed(next, "edited");
      return view(next);
    },
    async previewPlan(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      const planned = planFor(d, request.answer, request.note, decisions);
      return { plan: { actions: planned }, summary: planSummary(planned, request.answer) };
    },
    async recordOutcome(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, request.expectedVersion);
      requireDecider(d);
      requireNext(d, "decided");
      if (d.together) {
        throw fail(
          "invalid_transition",
          `This is decided together with ${names(parties(d).slice(1))}, so one answer is not final. Record your choice and make the final decision together. An app that does not offer that is too old: update it.`,
        );
      }
      if (request.answer.kind === "option" && !d.options.some((o) => o.id === (request.answer as { option: string }).option)) {
        throw fail("invalid_input", `The decision has no option ${request.answer.option}.`, { problems: [{ field: "answer.option", message: `The decision has no option ${request.answer.option}.` }] });
      }
      if (request.answer.kind === "other" && !request.answer.text.trim()) {
        throw fail("invalid_input", "The answer is empty.", { problems: [{ field: "answer.text", message: "The answer is empty." }] });
      }
      const trusted = request.trustedGrading === true;
      if (trusted) {
        // Core's `trusted_grading_problems`.
        const pick = d.grading?.report.pick.option;
        const message = !pick
          ? "The decision has no grading to go with. Ask for one, or give your own answer."
          : request.answer.kind === "option" && same(request.answer.option, pick)
            ? null
            : `Going with the grading means answering with its pick, option ${pick}.`;
        if (message) throw fail("invalid_input", message, { problems: [{ field: "trustedGrading", message }] });
      }
      const note = request.note?.trim() || null;
      const planned = planFor(d, request.answer, note, decisions);
      const next = bump(d, {
        status: { state: "decided" },
        outcome: { answer: request.answer, note, decidedBy: d.decider, decidedAt: iso(), ...(trusted ? { trustedGrading: true } : {}) },
      });
      const created = actionsFrom(planned, id, () => `a_${++actionNo}`, iso());
      actions = [...actions, ...created];
      const chosen = request.answer.kind === "option" ? next.options.find((o) => o.id === (request.answer as { option: string }).option) : null;
      const answered = request.answer.kind === "option" ? `option ${request.answer.option}, "${chosen?.title ?? ""}"` : request.answer.text.trim();
      record(id, "decided", `Answered: ${answered}${trusted ? " (not sure, trusting AI grading)" : ""}.`, trusted ? { note, trustedGrading: true } : { note });
      changed(next, "decided");
      return { decision: view(next), actions: created, summary: planSummary(planned, request.answer) };
    },
    async decideTogether(id, request) {
      await wait();
      guardService();
      const { expectedVersion, ...step } = request;
      return takeStep(MOCK_VIEWER, id, expectedVersion, step as TogetherStep);
    },
    decideTogetherAs(who, id, step) {
      return takeStep(who, id, find(id).version, step);
    },
    gradeAs(id, option) {
      // A grading with this pick, made from the last one's report.
      const d = find(id);
      const report = d.grading?.report ?? decisions.find((x) => x.grading)?.grading?.report;
      if (!report) throw fail("not_found", "The mock has no grading to copy.");
      const grades = d.options.map((o) => ({ ...(report.grades.find((g) => g.option === o.id) ?? report.grades[0]), option: o.id }));
      const next = bump(d, {
        grading: {
          report: { ...report, grades, addedOptions: [], pick: { option, reason: "It holds up best over time." } },
          model: "claude-opus-5-6",
          effort: "high",
          readAt: d.readAt,
          thread: "t-grader",
          gradedAt: new Date(now() + 1000).toISOString(),
        },
      });
      gradingsAskedFor.delete(id);
      record(id, "graded", `Graded by claude-opus-5-6 at high effort. It would choose option ${option}.`);
      changed(next, "graded");
      return view(next);
    },
    async confirmPlan(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      checkVersion(d, request.expectedVersion);
      if (!parties(d).some((who) => same(who, MOCK_VIEWER))) requireDecider(d);
      const mine = actions.filter((a) => a.decision === id);
      if (!mine.some((a) => a.state.state === "awaitingConfirmation" || a.state.state === "failed")) {
        throw fail("invalid_transition", "This was already confirmed.");
      }
      const confirming = mine.filter((a) => a.state.state === "awaitingConfirmation").length;
      actions = actions.map((a) =>
        a.decision === id && (a.state.state === "awaitingConfirmation" || a.state.state === "failed")
          ? { ...a, state: { state: "planned" }, updatedAt: iso() }
          : a,
      );
      if (confirming > 0) record(id, "planConfirmed", `Confirmed the answer. ${confirming === 1 ? "1 action runs" : `${confirming} actions run`}.`);
      changed(d, "actionsChanged");
      runLater(id);
      return actionViews(id);
    },
    async actions(id) {
      await wait();
      guardWeb();
      find(id);
      return actionViews(id);
    },
    async defer(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      if (request.until.kind === "date" && Date.parse(request.until.at) <= now()) {
        checkVersion(d, request.expectedVersion);
        throw fail("invalid_input", "The date to defer until has already passed.", { problems: [{ field: "until.at", message: "The date to defer until has already passed." }] });
      }
      if (request.until.kind === "event" && !request.until.name.trim()) {
        checkVersion(d, request.expectedVersion);
        throw fail("invalid_input", "The event's name is empty.", { problems: [{ field: "until.name", message: "The event's name is empty." }] });
      }
      const returnTo = d.status.state === "deferred" ? d.status.returnTo : (d.status.state as "draft" | "grading" | "needsYou");
      const until = request.until;
      const label = until.kind === "date" ? until.at.slice(0, 10) : until.name.trim();
      return move(id, request.expectedVersion, { state: "deferred", until, returnTo }, "deferred", `Deferred until ${label}.`);
    },
    async resume(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      if (d.status.state !== "deferred") throw fail("invalid_transition", "Only a deferred decision can be brought back.");
      const to = d.status.returnTo;
      const party = parties(d).some((who) => same(who, MOCK_VIEWER));
      return move(id, request.expectedVersion, { state: to } as Status, "resumed", `Brought back. It is now "${to}".`, !party);
    },
    async withdraw(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      if (!isDecider(d) && !same(d.filedBy.login, MOCK_VIEWER)) throw fail("not_allowed", `Only the decider, ${d.decider}, or whoever filed the decision may do this.`);
      requireReason(d, request.reason);
      const why = request.reason?.trim();
      return move(id, request.expectedVersion, { state: "withdrawn" }, "withdrawn", why ? `Withdrew the decision. ${why}` : "Withdrew the decision.", false);
    },
    async replace(id, request) {
      await wait();
      guardWeb();
      if (request.by === id) throw fail("invalid_transition", "A decision cannot replace itself.");
      requireReason(find(id), request.reason);
      if (id.startsWith("D-") && request.by.startsWith("L-")) throw fail("invalid_transition", "A decision in the team register cannot be replaced by a local one.");
      return move(id, request.expectedVersion, { state: "replaced", by: request.by }, "replaced", `Replaced by ${request.by}.`);
    },
    async notADecision(id, request) {
      await wait();
      guardWeb();
      requireReason(find(id), request.reason);
      return move(id, request.expectedVersion, { state: "notADecision" }, "notADecision", "Marked as not a decision.");
    },
    async changeType(id, request) {
      await wait();
      guardService();
      const d = find(id);
      requireDecider(d);
      checkVersion(d, request.expectedVersion);
      const here = d.id.startsWith("L-");
      if (here && request.visibility === "local") throw fail("invalid_transition", `${d.id} is on this computer already.`);
      if (here || request.visibility === "local") {
        // Moved: a copy with a number of the other register, and the one it was, closed.
        if (mode !== "app") throw fail("not_allowed", "Only a computer that keeps decisions can move one.");
        if (!isOpenStatus(d.status)) throw fail("invalid_transition", `${d.id} is not open any longer.`);
        if (d.together) throw fail("invalid_transition", "Colleagues are involved, so the decision cannot be taken off the team's register.");
        const movedId = nextId(here ? (request.visibility === "team" ? "D-" : "S-") : "L-");
        const copy: Decision = { ...d, id: movedId, visibility: request.visibility, grading: null, status: { state: "needsYou" }, version: 1, createdAt: iso(), updatedAt: iso() };
        const closed: Status = here ? { state: "replaced", by: movedId } : { state: "withdrawn" };
        decisions = [...decisions.map((x) => (x.id === d.id ? { ...x, status: closed, version: x.version + 1, updatedAt: iso() } : x)), copy];
        record(movedId, "filed", here ? `Moved here from a local decision (${d.id}).` : `Kept here instead of in the team's register, where it was ${d.id}.`);
        changed(find(d.id), "statusChanged");
        changed(copy, "filed");
        return view(copy);
      }
      if (d.visibility === request.visibility) {
        const message = request.visibility === "team" ? "The whole team can read it already." : "It is restricted already.";
        throw fail("invalid_input", `visibility: ${message}`, { problems: [{ field: "visibility", message }] });
      }
      // The same number, with the letter of its new type.
      const newId = `${request.visibility === "team" ? "D" : "S"}-${d.id.slice(2)}`;
      const next: Decision = { ...d, id: newId, visibility: request.visibility, version: d.version + 1, updatedAt: iso() };
      decisions = decisions.map((x) => (x.id === d.id ? next : x));
      events = events.map((e) => (e.decision === d.id ? { ...e, decision: newId } : e));
      actions = actions.map((a) => (a.decision === d.id ? { ...a, decision: newId } : a));
      record(newId, "updated", request.visibility === "team" ? "Shown to the whole team. Before, it was restricted." : "Made restricted. Only DCG team members, its decider, whoever filed it and any colleague involved can read it now.");
      changed(next, "edited");
      return view(next);
    },
    async previewMove(id, to) {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Moving a decision off a computer is only in the PR Status app.");
      const d = find(id);
      if (!d.id.startsWith("L-")) throw fail("invalid_transition", `${d.id} is already in the team register.`);
      if (to === "local") throw fail("invalid_transition", `${d.id} is on this computer already.`);
      return moveWarnings(d, to);
    },

    async cancelGrading(id, request) {
      await wait();
      guardWeb();
      // Core's rule (the register's `cancel_grading`): only a grading that
      // waits is cancelled, by whoever asked for it or by the decider. The
      // mock's jobs are never "being graded now", so that refusal is not
      // played here.
      const d = find(id);
      const askedBy = gradingsAskedFor.get(id);
      if (!askedBy) throw fail("invalid_transition", `No grading of ${id} is waiting, so there is none to cancel.`);
      if (!same(askedBy, MOCK_VIEWER) && !isDecider(d)) {
        throw fail("not_allowed", `The grading of ${id} waits for a computer of ${askedBy}. Only ${askedBy} or the decider, ${d.decider}, can cancel it.`);
      }
      gradingsAskedFor.delete(id);
      const summary = "Cancelled the grading that was asked for.";
      const reason = request.reason?.trim();
      record(id, "statusChanged", reason ? `${summary} ${reason}` : summary, reason ? { gradingCancelled: true, reason } : { gradingCancelled: true });
      changed(d, "jobsChanged");
      return view(d);
    },
    async requestRegrade(id, request) {
      await wait();
      guardWeb();
      // Core's rule (the register's `ask_for_grading`): asked for, never
      // automatic; the decision stays with its decider meanwhile. The job
      // is for the asker's computers: one that waits for the viewer is the
      // answer, one that waits for someone else is replaced.
      let d = find(id);
      if (d.status.state === "deferred") throw fail("invalid_transition", `${id} is put aside. Bring it back before asking for a grading.`);
      if (!["draft", "grading", "needsYou"].includes(d.status.state)) {
        throw fail("invalid_transition", `${id} is no longer waiting for its answer, so it is not graded.`);
      }
      if (d.status.state !== "needsYou") {
        d = bump(d, { status: { state: "needsYou" } });
        changed(d, "statusChanged");
      }
      // The job is planned as core plans it, from the level the view shows.
      const asked = view(d);
      const plan = neededGrading(d.cannotBeUndone, asked.level, d.gradingDepth);
      const job = { id: `job_${id}`, decision: id, ...plan, runBy: MOCK_VIEWER, state: { state: "queued" as const }, attempts: 0, createdAt: iso(), updatedAt: iso() };
      if (gradingsAskedFor.get(id) === MOCK_VIEWER) return { decision: asked, job };
      gradingsAskedFor.set(id, MOCK_VIEWER);
      const summary = d.grading ? "Asked for it to be graded again." : "Asked for a grading.";
      const reason = request.reason?.trim();
      record(id, "gradingRequested", reason ? `${summary} ${reason}` : summary, reason ? { reason } : null);
      changed(d, "jobsChanged");
      if (simulateRunner) {
        setTimeout(() => {
          const current = decisions.find((x) => x.id === id);
          if (!current || !gradingsAskedFor.has(id) || current.status.state !== "needsYou") return;
          gradingsAskedFor.delete(id);
          const model = plan.grader === "top" ? MOCK_TOP_MODEL : MOCK_STANDARD_MODEL;
          const earlier = current.grading;
          const fresh = store({
            ...current,
            readAt: earlier ? earlier.readAt : current.readAt,
            links: current.links.map((l) =>
              l.target.kind === "pullRequest" && l.target.observed
                ? { ...l, target: { ...l.target, observed: null } }
                : l,
            ),
            grading: {
              ...(earlier ?? mockGrading(current)),
              // The model and the effort are the ones the job was planned with.
              model,
              effort: plan.effort,
              gradedAt: iso(),
              // The job was the asker's, so their computer handed it in.
              gradedBy: { login: MOCK_VIEWER, computer: MOCK_COMPUTER },
              readAt: current.readAt,
            },
            version: current.version + 1,
            updatedAt: iso(),
          });
          record(id, "graded", `${earlier ? "Graded again" : "Graded"} by ${model}.`);
          changed(fresh, "graded");
        }, 3000);
      }
      return { decision: asked, job };
    },
    async askFollowUp(id, request) {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Asking the grader a follow-up is only in the PR Status app.");
      const d = find(id);
      if (!d.grading) throw fail("invalid_transition", "There is no grading to ask about yet.");
      if (!request.text.trim()) throw fail("invalid_input", "The question is empty.", { problems: [{ field: "text", message: "The question is empty." }] });
      if (!runner.enabled) {
        throw fail("not_allowed", "Turn on \"This computer carries out decisions\" in the Decisions settings to ask the grader a follow-up.");
      }
      const text = request.text.trim();
      record(id, "commented", text, { text, kind: "question" });
      changed(d, "commented");
      if (simulateRunner) {
        // The grader's reply, a little later, from the thread that graded.
        const thread = d.grading.thread;
        setTimeout(() => {
          const reply = "Two callers use the old name, both in the wallet. Neither is released yet, so either option is safe to take now.";
          const e = record(id, "commented", reply, { text: reply, kind: "reply" });
          events = events.map((x) => (x.id === e.id ? { ...x, who: { login: MOCK_VIEWER, thread } } : x));
          changed(find(id), "commented");
        }, 3000);
      }
    },
    async comment(id, request) {
      await wait();
      guardWeb();
      const d = find(id);
      if (!request.text.trim()) throw fail("invalid_input", "The comment is empty.", { problems: [{ field: "text", message: "The comment is empty." }] });
      const text = request.text.trim();
      const e = record(d.id, "commented", text.length > 300 ? `${text.slice(0, 297).trimEnd()}...` : text, { text });
      changed(d, "commented");
      return e;
    },
    async events(query) {
      await wait();
      guardWeb();
      const questions = new Map(decisions.map((d) => [d.id, d]));
      const rows = events
        .filter((e) => reachable({ id: e.decision }))
        .filter((e) => !query.decision || e.decision === query.decision)
        .filter((e) => !query.person || same(e.who.login, query.person))
        .filter((e) => !query.kind || e.kind === query.kind)
        .filter((e) => !query.project || same(questions.get(e.decision)?.project, query.project))
        .filter((e) => !query.area || same(questions.get(e.decision)?.area, query.area))
        .filter((e) => !query.from || Date.parse(e.at) >= Date.parse(query.from))
        .filter((e) => !query.to || Date.parse(e.at) < Date.parse(query.to))
        .filter((e) => words(`${e.summary} ${questions.get(e.decision)?.question ?? ""}`, query.text))
        .sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || b.id.localeCompare(a.id))
        .map((event) => {
          const d = questions.get(event.decision);
          return { event, question: d?.question ?? "", project: d?.project ?? null, area: d?.area ?? null };
        });
      return page(rows, query.cursor, query.limit);
    },
    async inbox(query) {
      await wait();
      guardWeb();
      const want = query.state ?? "new";
      return page(
        drafts.filter((d) => d.state.state === want).sort((a, b) => Date.parse(b.foundAt) - Date.parse(a.foundAt)),
        query.cursor,
        query.limit,
      );
    },
    async confirmDraft(draftId, request) {
      await wait();
      guardWeb();
      const draft = drafts.find((d) => d.id === draftId);
      if (!draft) throw fail("not_found", `There is no draft ${draftId}.`);
      if (draft.state.state !== "new") throw fail("invalid_transition", "This draft has already been confirmed or dismissed.");
      const d = fileDecision(request.filing ?? draft.filing);
      const settled: InboxDraft = { ...draft, state: { state: "confirmed", decision: d.id, at: iso() } };
      drafts = drafts.map((x) => (x.id === draftId ? settled : x));
      emit({ subject: "inbox", seq: ++seq, at: iso(), draft: draftId });
      return { draft: settled, decision: view(d) };
    },
    async dismissDraft(draftId, request) {
      await wait();
      guardWeb();
      const draft = drafts.find((d) => d.id === draftId);
      if (!draft) throw fail("not_found", `There is no draft ${draftId}.`);
      if (draft.state.state !== "new") throw fail("invalid_transition", "This draft has already been confirmed or dismissed.");
      if (!request.reason.trim()) throw fail("invalid_input", "Say why it is not a decision to file.", { problems: [{ field: "reason", message: "Say why it is not a decision to file." }] });
      const settled: InboxDraft = { ...draft, state: { state: "dismissed", reason: request.reason.trim(), at: iso() } };
      drafts = drafts.map((x) => (x.id === draftId ? settled : x));
      emit({ subject: "inbox", seq: ++seq, at: iso(), draft: draftId });
      return settled;
    },
    async people() {
      await wait();
      guardService();
      return people;
    },
    async addPerson(request) {
      await wait();
      guardService();
      const login = request.login.trim().replace(/^@/, "");
      if (!/^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/.test(login)) {
        throw fail("invalid_input", `"${request.login}" is not a valid GitHub login.`, { problems: [{ field: "login", message: `"${request.login}" is not a valid GitHub login.` }] });
      }
      const listed = people.find((p) => same(p.login, login));
      if (listed && request.dcg == null && request.overrides == null && request.cto == null) throw fail("invalid_input", `${login} is already on the list.`);
      if (listed) {
        const marked: Person = {
          ...listed,
          dcg: request.dcg ?? listed.dcg,
          overrides: request.overrides ?? listed.overrides,
          cto: request.cto ?? listed.cto,
        };
        people = people.map((p) => (p === listed ? marked : p));
        return marked;
      }
      const person: Person = { login, admin: false, dcg: request.dcg ?? false, addedBy: MOCK_VIEWER, addedAt: iso() };
      people = [...people, person];
      return person;
    },
    async removePerson(login: Login) {
      await wait();
      guardService();
      if (same(login, MOCK_VIEWER)) throw fail("not_allowed", "You cannot take yourself off the list.");
      if (!people.some((p) => same(p.login, login))) throw fail("not_found", `There is no person ${login}.`);
      people = people.filter((p) => !same(p.login, login));
    },
    async devices() {
      await wait();
      guardService();
      return devices;
    },
    async createDevice(request) {
      await wait();
      guardService();
      const name = request.name.trim();
      if (!name) throw fail("invalid_input", "Give the device a name.", { problems: [{ field: "name", message: "Give the device a name." }] });
      const kind = request.kind ?? "person";
      // As core's register: only an admin's token may read the feed.
      if (kind === "feed" && !people.some((p) => same(p.login, MOCK_VIEWER) && p.admin)) {
        throw fail("not_allowed", `Only an admin may make a feed token, and ${MOCK_VIEWER} is not one.`);
      }
      const device: Device = { id: `dev-${devices.length + 1}`, name, owner: MOCK_VIEWER, kind, createdAt: iso(), lastSeenAt: null, revokedAt: null };
      devices = [...devices, device];
      return { device, token: `dt_live_${Math.random().toString(36).slice(2, 12)}${Math.random().toString(36).slice(2, 12)}` };
    },
    async revokeDevice(id) {
      await wait();
      guardService();
      const device = devices.find((d) => d.id === id);
      if (!device) throw fail("not_found", `There is no device ${id}.`);
      devices = devices.map((d) => (d.id === id ? { ...d, revokedAt: iso() } : d));
    },
    expectations: async (query) => (await expectationsMock()).expectations(query),
    expectation: async (id) => (await expectationsMock()).expectation(id),
    fileExpectation: async (request) => (await expectationsMock()).fileExpectation(request),
    moveExpectation: async (id, request) => (await expectationsMock()).moveExpectation(id, request),
    traceExpectation: async (id) => (await expectationsMock()).traceExpectation(id),
    teams: async () => (await expectationsMock()).teams(),
    putTeam: async (team, request) => (await expectationsMock()).putTeam(team, request),
    removeTeam: async (team) => (await expectationsMock()).removeTeam(team),
    simulateExpectationMove(id, notify = true) {
      // At once when the expectations are loaded, as a test that has read one expects.
      if (expectations) expectations.simulateExpectationMove(id, notify);
      else void expectationsMock().then((loaded) => loaded.simulateExpectationMove(id, notify));
    },
    questions: async (query) => (await questionsMock()).questions(query),
    question: async (id) => (await questionsMock()).question(id),
    fileQuestion: async (request) => (await questionsMock()).fileQuestion(request),
    moveQuestion: async (id, request) => (await questionsMock()).moveQuestion(id, request),
    async prepareQuestion(request) {
      await wait();
      // The runner's settings as they are now, or none on the web page, which never acts in T3 Code.
      return (await questionsMock()).prepareQuestion(request, mode === "app" ? runner : null);
    },
    async expectationTasking(id) {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Tasking an agent with an expectation is only in the PR Status app.");
      return { projects: t3Installed ? [...MOCK_T3_PROJECTS] : null, other: otherComputer, started: [...(tasked.get(id) ?? [])] };
    },
    async taskExpectation(request) {
      await wait();
      // As the runner (`runner/expectations.rs`): the switch, the note, the expectation as the register has it, the folder, the day's cap.
      if (mode !== "app") throw fail("not_allowed", "Tasking an agent with an expectation is only in the PR Status app.");
      if (!runner.enabled) {
        throw fail("not_allowed", 'Turn on "This computer carries out decisions" in the Decisions settings to task an agent with an expectation.');
      }
      if (request.note.trim().length > 4000) {
        throw fail("invalid_input", "What was sent is not acceptable.", { problems: [{ field: "note", message: "The note is longer than 4000 characters." }] });
      }
      const { expectation } = await (await expectationsMock()).expectation(request.id);
      if (!same(answersFor(expectation.expectedOf), MOCK_VIEWER)) {
        throw fail("not_allowed", `${request.id} is expected of ${partyText(expectation.expectedOf)}, so it is theirs to task an agent with.`);
      }
      if (!isOpenExpectation(expectation.state)) {
        throw fail("invalid_transition", `${request.id} is closed, so there is nothing left to work on.`);
      }
      const badProject = (where: string) =>
        fail("invalid_input", "What was sent is not acceptable.", { problems: [{ field: "project", message: `Choose one of T3 Code's projects on ${where}.` }] });
      let folder = request.project.trim();
      let environment: string | null = null;
      if (request.on === "otherComputer") {
        if (!otherComputer) {
          throw fail("unavailable", "PR Status is not connected to T3 Code on another computer with a sign-in that can start threads.");
        }
        if (otherComputer.message) throw fail("unavailable", `${otherComputer.label} cannot be asked now. ${otherComputer.message}`);
        const there = otherComputer.projects.find((project) => project.id === folder);
        if (!there) throw badProject(otherComputer.label);
        folder = there.root;
        environment = otherComputer.label;
      } else {
        if (!t3Installed) throw fail("unavailable", "T3 Code is not installed on this computer, so no thread can be started here.");
        if (!MOCK_T3_PROJECTS.some((project) => project.root === folder)) throw badProject("this computer");
      }
      if (taskedToday >= runner.maxStartsPerDay) throw fail("rate_limited", `Today's limit of ${runner.maxStartsPerDay} started threads is reached.`);
      taskedToday += 1;
      const thread = `thr_task_${taskedToday}`;
      tasked.set(request.id, [{ thread, project: folder, environment, startedAt: iso() }, ...(tasked.get(request.id) ?? [])]);
      return { thread };
    },
    simulateQuestionMove(id, notify = true) {
      // Before whatever call is made next: that one waits for the same load.
      void questionsMock().then((loaded) => loaded.simulateQuestionMove(id, notify));
    },
    moveQuestionAs: async (who, id, movement) => (await questionsMock()).moveQuestionAs(who, id, movement),
    roadmapMock,
    roadmapRunsMock: runsMock,
    askRoadmapRun: async (request) => (await runsMock()).askRoadmapRun(request),
    roadmapRuns: async (query) => (await runsMock()).roadmapRuns(query),
    roadmapRun: async (id) => (await runsMock()).roadmapRun(id),
    stopRoadmapRun: async (id) => (await runsMock()).stopRoadmapRun(id),
    qaCoverage: async (query) => (await runsMock()).qaCoverage(query),
    roadmap: async (query) => (await roadmapMock()).roadmap(query),
    epic: async (id) => (await roadmapMock()).epic(id),
    createEpic: async (request) => (await roadmapMock()).createEpic(request),
    updateEpic: async (id, request) => (await roadmapMock()).updateEpic(id, request),
    joinEpic: async (id, request) => (await roadmapMock()).joinEpic(id, request),
    leaveEpic: async (id, request) => (await roadmapMock()).leaveEpic(id, request),
    putCategory: async (category, request) => (await roadmapMock()).putCategory(category, request),
    removeCategory: async (category) => (await roadmapMock()).removeCategory(category),
    meetingsMock,
    meetings: async (query) => (await meetingsMock()).meetings(query),
    meeting: async (id) => (await meetingsMock()).meeting(id),
    editMeetingDraft: async (id, draft, request) => (await meetingsMock()).editMeetingDraft(id, draft, request),
    confirmMeetingDraft: async (id, draft, request) => (await meetingsMock()).confirmMeetingDraft(id, draft, request),
    discardMeetingDraft: async (id, draft, request) => (await meetingsMock()).discardMeetingDraft(id, draft, request),
    bringInMeeting: async (request) => (await meetingsMock()).bringInMeeting(request),
    meetingQueue: async () => (await meetingsMock()).meetingQueue(),
    forgetMeeting: async (id) => (await meetingsMock()).forgetMeeting(id),
    draftMeeting: async (id) => (await meetingsMock()).draftMeeting(id),
    google: async () => (await meetingsMock()).google(),
    googleSignIn: async () => (await meetingsMock()).googleSignIn(),
    googleSignOut: async () => (await meetingsMock()).googleSignOut(),
    setGoogleReading: async (settings) => (await meetingsMock()).setGoogleReading(settings),
    async groupRoadmapNow() {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Grouping the roadmap is only in the PR Status app.");
      // The runner's settings as they are now: both switches have to be on.
      if (!runner.enabled) throw fail("not_allowed", MOCK_GROUP_RUNNER_OFF);
      if (!runner.groupRoadmap) throw fail("not_allowed", MOCK_GROUP_SWITCH_OFF);
      const roadmap = await roadmapMock();
      // In a browser the run takes a moment, as a thread would; in tests it
      // stays in flight until the test ends it.
      await roadmap.groupNow(false);
      if (simulateRunner) setTimeout(() => void roadmap.finishGrouping().catch(() => undefined), MOCK_GROUPING_MS);
    },
    nudgeSettings: async () => (await nudgesMock()).nudgeSettings(),
    putNudgeSettings: async (request) => (await nudgesMock()).putNudgeSettings(request),
    async connection() {
      await wait();
      if (mode === "web") {
        return serviceUp()
          ? { address: MOCK_ADDRESS, state: "connected", login: MOCK_VIEWER, message: null }
          : connection.state === "unreachable"
            ? connection
            : { address: MOCK_ADDRESS, state: "signedOut", login: null, message: "Sign in with GitHub to see the team's decisions." };
      }
      return connection;
    },
    async setAddress(address) {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Setting the service's address is only in the PR Status app.");
      const trimmed = address?.trim().replace(/\/+$/, "") ?? null;
      if (trimmed && !/^https:\/\//.test(trimmed) && !/^http:\/\/(localhost|127\.|[^/]+\.local)/.test(trimmed)) {
        throw fail("invalid_input", "Use an https:// address.", { problems: [{ field: "address", message: "Use an https:// address." }] });
      }
      connection = trimmed
        ? { address: trimmed, state: "signedOut", login: null, message: "Sign in with a device token made on the service's page." }
        : { address: null, state: "notSetUp", login: null, message: "Set the address of your team's decisions service." };
      emit({ subject: "connection", connection });
      return connection;
    },
    async signIn(token) {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Signing in with a device token is only in the PR Status app.");
      if (!connection.address) throw fail("invalid_input", "Set the service's address first.");
      if (!token.trim()) throw fail("invalid_input", "Paste the device token.", { problems: [{ field: "token", message: "Paste the device token." }] });
      if (token.trim() === MOCK_BAD_TOKEN) throw fail("unauthorized", "The service did not accept that token. Make a new one and try again.");
      connection = { address: connection.address, state: "connected", login: MOCK_VIEWER, message: null };
      emit({ subject: "connection", connection });
      return connection;
    },
    async signOut() {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Signing out a device is only in the PR Status app.");
      connection = { address: connection.address, state: connection.address ? "signedOut" : "notSetUp", login: null, message: "Sign in with a device token made on the service's page." };
      emit({ subject: "connection", connection });
      return connection;
    },
    async runnerSettings() {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Carrying out decisions is only in the PR Status app.");
      return runner;
    },
    async setRunnerSettings(settings) {
      await wait();
      if (mode !== "app") throw fail("not_allowed", "Carrying out decisions is only in the PR Status app.");
      if (!Number.isInteger(settings.maxStartsPerDay) || settings.maxStartsPerDay < 1 || settings.maxStartsPerDay > 50) {
        throw fail("invalid_input", "Choose between 1 and 50 threads a day.", { problems: [{ field: "maxStartsPerDay", message: "Choose between 1 and 50 threads a day." }] });
      }
      runner = settings;
      return runner;
    },
    onChange(cb): Promise<Unsubscribe> {
      listeners.add(cb);
      return Promise.resolve(() => void listeners.delete(cb));
    },
    simulateEdit(id, notify = true) {
      const d = decisions.find((x) => x.id === id);
      if (!d) return;
      const next = store({ ...d, version: d.version + 1, updatedAt: iso() });
      if (notify) changed(next, "edited");
    },
  };
  return api;
}

const EFFORT_SCORE: Record<OptionEffort, number> = { none: 10, small: 8, medium: 6, large: 4 };

/**
 * The first grading the mock's pretend grader hands in: every option graded,
 * with the filer's pros and cons (or one plain line), and the first option
 * picked. Its model and effort are set from the job.
 */
function mockGrading(d: Decision): Grading {
  return {
    report: {
      grades: d.options.map((o, i) => ({
        option: o.id,
        scores: { fit: Math.max(8 - i, 0), longTerm: Math.max(8 - i, 0), safety: 8, undo: o.canBeUndone ? 8 : 3, effort: EFFORT_SCORE[o.effort], speed: 7, rules: 8 },
        pros: o.pros.length ? o.pros : [`It does what "${o.title}" says.`],
        cons: o.cons.length ? o.cons : ["No downside found beyond the work."],
      })),
      addedOptions: [],
      pick: { option: d.options[0].id, reason: "It fits the goal best of the options given." },
      confidence: "medium",
      verified: [],
      unverified: [],
      wouldChangeMind: [],
      conflicts: [],
      proposedLevel: d.importance.level,
      proposedCannotBeUndone: d.cannotBeUndone,
    },
    model: MOCK_TOP_MODEL,
    effort: "high",
    readAt: d.readAt,
    thread: `thr_grade_${d.id}`,
    gradedAt: new Date().toISOString(),
    gradedBy: { login: MOCK_VIEWER, computer: MOCK_COMPUTER },
  };
}

function emptyFiling(): NewDecision {
  return {
    question: "",
    whyItMatters: "",
    decider: null,
    project: null,
    area: null,
    cannotBeUndone: false,
    gradingDepth: "full",
    options: [],
    authorPick: null,
    links: [],
    linkedDecisions: [],
    readAt: [],
    dueAt: null,
    visibility: "team",
  };
}

/** The views a test can look at without a store: the same made-up data, worked out. */
export function mockViews(now: number = Date.now()): DecisionView[] {
  const { decisions } = mockData(now);
  return decisions.map((d) => viewOf(d, decisions, now));
}
