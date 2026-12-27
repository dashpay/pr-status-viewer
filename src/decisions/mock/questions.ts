// Questions in the mock backend: made-up data, kept in memory, and the calls
// of the contract over it. Every rule is `questionEngine.ts`, the mock's copy
// of core's; this file only looks up what those rules ask about (the team,
// whether whoever is asked may sign in, the decisions that wait on the
// answer), as the register's engine does, and announces each change.
//
// The made-up data is asked and moved through the rules, step by step, so it
// can only hold what the real register could hold: one that waits on the
// viewer with Yes and No to pick from, one the viewer asked that is answered
// (and whose thread was told), one the viewer asked that was asked back, one
// between other people, one the viewer asked of a team, one the viewer
// answered, and one that was withdrawn.

import { DecisionsError, type DecisionsApi } from "../api";
import type {
  DecisionId,
  DecisionsChange,
  ListQuestionsQuery,
  Login,
  NewQuestion,
  Page,
  Person,
  PrepareQuestionRequest,
  PrepareQuestionResponse,
  Problem,
  Question,
  QuestionId,
  QuestionMove,
  QuestionView,
  RunnerSettings,
  Team,
} from "../types";
import { invalid } from "./expectationEngine";
import {
  applyQuestionMove,
  askedPerson,
  claimNotice,
  isOpenQuestion,
  needsTelling,
  newQuestionProblems,
  questionFromFiling,
  questionNumber,
  questionViewOf,
  questionWaitsOn,
} from "./questionEngine";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const same = (a: string | null | undefined, b: string | null | undefined) =>
  a != null && b != null && a.toLowerCase() === b.toLowerCase();

/** The people the made-up questions are between, beside the viewer. They are on the mock's list of people. */
export const MOCK_ASKER = "lklimek";
export const MOCK_ANSWERER = "shumkov";
export const MOCK_OTHER = "octo-dev";
/** The device the mock's viewer tells threads from. */
export const MOCK_DEVICE = "dev_mock";
/** The repositories the mock's computer has a T3 Code project for. */
export const MOCK_T3_REPOS: readonly string[] = ["dashpay/platform"];

/** The team one made-up question is for. The expectations mock holds the same one. */
const MOBILE: Team = { name: "mobile", title: "Mobile", lead: MOCK_ASKER, members: [MOCK_ANSWERER, MOCK_OTHER] };

/** The made-up questions, built around `now` for `viewer`. */
export function mockQuestionData(now: number, viewer: Login): Question[] {
  const ago = (days: number, hours = 0) => now - days * DAY - hours * HOUR;
  const all: Question[] = [];
  const person = (login: Login) => ({ kind: "person" as const, login });

  const ask = (by: Login, when: number, filing: Pick<NewQuestion, "question" | "askedOf"> & Partial<NewQuestion>): QuestionId => {
    const whole: NewQuestion = { context: "", choices: [], project: null, blocks: [], threads: [], ...filing };
    const id = `Q-${all.length + 1}`;
    all.push(questionFromFiling(whole, id, by, { team: whole.askedOf.kind === "team" ? MOBILE : null }, when));
    return id;
  };
  const move = (id: QuestionId, who: Login, when: number, movement: QuestionMove) => {
    const at = all.findIndex((q) => q.id === id);
    all[at] = applyQuestionMove(all[at], movement, who, all[at].version, when);
  };

  // Waits on the viewer, with Yes and No to pick from, and has for three days.
  ask(MOCK_ASKER, ago(3), {
    question: "Are we using ML-DSA-44 for voting keys?",
    context: "The wallet has to know the key size before the 5.2 freeze.",
    askedOf: person(viewer),
    choices: ["Yes", "No"],
    project: "dashpay/platform",
    blocks: [{ kind: "pullRequest", repo: "dashpay/platform", number: 6101 }],
  });

  // The viewer asked; it is answered in the other's own words, and the thread was told.
  const rename = ask(viewer, ago(2), {
    question: "Does the SDK's fetch rename need a deprecation cycle?",
    askedOf: person(MOCK_ANSWERER),
    project: "dashpay/platform",
    blocks: [{ kind: "decision", decision: "D-12" }],
    threads: ["thr_fetch_rename"],
  });
  move(rename, MOCK_ANSWERER, ago(1), { move: "answer", choice: null, text: "No. Neither caller is released yet, so the old name can go at once." });
  const told = all.findIndex((q) => q.id === rename);
  all[told] = claimNotice(all[told], viewer, MOCK_DEVICE, ago(1) + 60_000).question;

  // The viewer asked; the other side asked back. The viewer's move.
  const review = ask(viewer, ago(1), {
    question: "Can the signer review start before the key type is decided?",
    askedOf: person(MOCK_OTHER),
    choices: ["Yes", "No"],
    project: "dashpay/platform",
  });
  move(review, MOCK_OTHER, ago(0, 6), { move: "askBack", question: "Which key types are still on the table?" });

  // Between two other people.
  ask(MOCK_ASKER, ago(0, 5), {
    question: "Is the testnet reset still planned for January?",
    askedOf: person(MOCK_ANSWERER),
  });

  // The viewer asked a team: it went to the team's lead. A thread waits on it.
  ask(viewer, ago(0, 3), {
    question: "Will the iOS build move to Xcode 17 before the 5.2 release?",
    context: "The CI images are rebuilt next week either way.",
    askedOf: { kind: "team", team: "mobile" },
    choices: ["Yes", "No", "Not decided yet"],
    project: "dashpay/platform",
    blocks: [{ kind: "epic", repo: "dashpay/platform", number: 7005 }],
    threads: ["thr_ios_build"],
  });

  // The viewer was asked and answered with a choice and a note. They can still change it.
  const survey = ask(MOCK_ANSWERER, ago(7), {
    question: "Should the survey of quorum proofs cover Evo nodes?",
    askedOf: person(viewer),
    choices: ["Yes", "No"],
  });
  move(survey, viewer, ago(6), { move: "answer", choice: 0, text: "They hold most of the stake." });

  // Withdrawn, with the reason.
  const spec = ask(viewer, ago(4), {
    question: "Where is the fee schedule for identity top-ups written down?",
    askedOf: person(MOCK_ASKER),
  });
  move(spec, viewer, ago(3, 20), { move: "withdraw", reason: "Found it in the protocol spec." });

  return all;
}

/** Core's `ListQuestionsQuery::allows`. */
function allows(query: ListQuestionsQuery, q: Question): boolean {
  const show = query.show ?? "open";
  if (show === "open" && !isOpenQuestion(q)) return false;
  if (show === "closed" && isOpenQuestion(q)) return false;
  if (query.involves && !same(q.askedBy, query.involves) && !same(askedPerson(q), query.involves)) return false;
  if (query.waitsOn && !same(questionWaitsOn(q), query.waitsOn)) return false;
  if (query.needsTelling != null && needsTelling(q) !== query.needsTelling) return false;
  return true;
}

/** What the rest of the mock hands in. */
export interface MockQuestionsDeps {
  /** The made-up data to start from. */
  data: Question[];
  viewer: Login;
  now(): number;
  /** The call's latency. */
  wait(): Promise<void>;
  /** Throws while the team's service does not answer: there is no question on one computer alone. */
  guard(): void;
  /** The people who may sign in, as they are now. */
  people(): Person[];
  /** The teams, as they are now. */
  teams(): Promise<Team[]>;
  /** True when the team's register holds this decision. */
  decisionExists(id: DecisionId): boolean;
  /** True when this key already filed something else. */
  keyFiledSomethingElse(key: string): boolean;
  /** The next number of the change stream. */
  nextSeq(): number;
  emit(change: DecisionsChange): void;
}

export type MockQuestionsApi = Pick<DecisionsApi, "questions" | "question" | "fileQuestion" | "moveQuestion"> & {
  /**
   * The other side moves: the question's version goes up by one, as on the
   * service. `notify: false` holds back the change event, as a stream that has
   * not caught up yet.
   */
  simulateQuestionMove(id: QuestionId, notify?: boolean): void;
  /** Someone else makes this move, as the service would record it, and the change is announced. */
  moveQuestionAs(who: Login, id: QuestionId, move: QuestionMove): QuestionView;
  /**
   * The desktop app's "Have an agent prepare it as a decision": refuses as the
   * runner does, and otherwise counts one more started thread and answers with
   * a made-up thread. `runner` is the switch and its cap as they are now, or
   * null where there is no runner (the web page). No question is asked.
   */
  prepareQuestion(request: PrepareQuestionRequest, runner: RunnerSettings | null): PrepareQuestionResponse;
};

export function createMockQuestions(deps: MockQuestionsDeps): MockQuestionsApi {
  const { viewer, now, wait, guard } = deps;
  let all: Question[] = deps.data;
  const filedKeys = new Map<string, QuestionId>();
  /** Threads started today to prepare a question as a decision. */
  let prepared = 0;

  const iso = () => new Date(now()).toISOString();
  const view = (q: Question): QuestionView => questionViewOf(q, viewer, now());
  const find = (id: QuestionId): Question => {
    const found = all.find((q) => q.id === id);
    if (!found) throw new DecisionsError({ code: "not_found", message: `There is no question ${id}.` });
    return found;
  };
  const changed = (q: Question) => deps.emit({ subject: "question", seq: deps.nextSeq(), at: iso(), question: q.id, version: q.version });
  const store = (q: Question) => {
    all = all.map((x) => (x.id === q.id ? q : x));
    changed(q);
  };
  /** Core's refusal of someone who could never answer. */
  const notOnTheList = (who: Login, field: string): Problem | null =>
    deps.people().some((p) => same(p.login, who))
      ? null
      : { field, message: `${who} is not on the list of people who may sign in, so could never answer.` };
  /** What is wrong with naming a decision from a question, if anything. */
  const decisionProblem = (decision: DecisionId): string | null => {
    if (decision.startsWith("L-")) {
      return `${decision} is a local decision, kept on one computer. Only a decision in the team's register can be named here.`;
    }
    return deps.decisionExists(decision) ? null : `There is no decision ${decision}.`;
  };

  return {
    async questions(query): Promise<Page<QuestionView>> {
      await wait();
      guard();
      const rows = [...all]
        .sort((a, b) => questionNumber(b.id) - questionNumber(a.id))
        .filter((q) => allows(query, q))
        .map(view);
      const offset = Number(query.cursor ?? 0) || 0;
      const size = Math.max(1, Math.min(200, query.limit ?? 50));
      return { items: rows.slice(offset, offset + size), nextCursor: offset + size < rows.length ? String(offset + size) : null };
    },

    async question(id) {
      await wait();
      guard();
      return view(find(id));
    },

    async fileQuestion(request) {
      await wait();
      guard();
      const known = filedKeys.get(request.key);
      if (known) return { question: view(find(known)), alreadyExisted: true };
      if (deps.keyFiledSomethingElse(request.key)) {
        throw invalid([{ field: "key", message: "This key has already filed something else. Use a new key for a question." }]);
      }
      const filing = request.question;
      const of = filing.askedOf;
      const team = of.kind === "team" ? ((await deps.teams()).find((t) => t.name === of.team) ?? null) : null;
      const context = { team };
      const problems = newQuestionProblems(filing, viewer, context);
      if (of.kind === "person") {
        const problem = notOnTheList(of.login, "askedOf");
        if (problem) problems.push(problem);
      }
      filing.blocks.forEach((blocked, index) => {
        if (blocked.kind !== "decision") return;
        const problem = decisionProblem(blocked.decision);
        if (problem) problems.push({ field: `blocks[${index}]`, message: problem });
      });
      if (problems.length) throw invalid(problems);
      const id = `Q-${Math.max(0, ...all.map((q) => questionNumber(q.id))) + 1}`;
      const asked = questionFromFiling(filing, id, viewer, context, now());
      all = [...all, asked];
      filedKeys.set(request.key, id);
      changed(asked);
      return { question: view(asked), alreadyExisted: false };
    },

    async moveQuestion(id, request) {
      await wait();
      guard();
      const { version, ...movement } = request;
      const moved = applyQuestionMove(find(id), movement, viewer, version, now());
      store(moved);
      return view(moved);
    },

    simulateQuestionMove(id, notify = true) {
      const q = all.find((x) => x.id === id);
      if (!q) return;
      const next = { ...q, version: q.version + 1, updatedAt: iso() };
      all = all.map((x) => (x.id === id ? next : x));
      if (notify) changed(next);
    },

    moveQuestionAs(who, id, movement) {
      const before = find(id);
      const moved = applyQuestionMove(before, movement, who, before.version, now());
      store(moved);
      return view(moved);
    },

    prepareQuestion(request, runner) {
      if (!runner) {
        throw new DecisionsError({ code: "not_allowed", message: "Having an agent prepare a question as a decision is only in the PR Status app." });
      }
      if (!runner.enabled) {
        throw new DecisionsError({
          code: "not_allowed",
          message: 'Turn on "This computer carries out decisions" in the Decisions settings to have an agent prepare a question as a decision.',
        });
      }
      // Core's own checks of a question, as the runner makes them before it starts anything.
      const asked: NewQuestion = {
        question: request.question,
        context: request.context,
        askedOf: { kind: "person", login: request.askedOf },
        choices: [],
        project: request.project,
        blocks: request.blocks,
        threads: [],
      };
      const problems = newQuestionProblems(asked, viewer, { team: null });
      if (!MOCK_T3_REPOS.includes(request.project.toLowerCase())) {
        problems.push({
          field: "project",
          message: `No T3 Code project on this computer is a clone of ${request.project}, so there is nowhere to start the thread.`,
        });
      }
      if (problems.length) throw invalid(problems);
      if (prepared >= runner.maxStartsPerDay) {
        throw new DecisionsError({ code: "rate_limited", message: `Today's limit of ${runner.maxStartsPerDay} started threads is reached.` });
      }
      prepared += 1;
      return { thread: `thr_prepare_${prepared}` };
    },
  };
}
