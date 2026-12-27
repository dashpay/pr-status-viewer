// Expectations and teams in the mock backend: made-up data, kept in memory,
// and the calls of the contract over it. Every rule is `expectationEngine.ts`,
// the mock's copy of core's; this file only looks up what those rules ask
// about (the parent, the team, the cause an explanation names, whether
// whoever it is expected of may sign in), as the register's engine does, and
// announces each change.
//
// The made-up data is filed and moved through the rules, step by step, so it
// can only hold what the real register could hold: a chain of three (a
// feature expected of the mobile team's lead, whose date moved once, a part
// of it expected of a second person, a part of that expected of a third,
// which is late), two that wait on the viewer (one of them countered, the
// other set by an agent in a teammate's name), one the viewer agreed to
// that is due soon, one met and one declined.

import { DecisionsError, type DecisionsApi } from "../api";
import type {
  DecisionId,
  DecisionsChange,
  Expectation,
  ExpectationId,
  ExpectationView,
  ListExpectationsQuery,
  Login,
  Move,
  NewExpectation,
  Page,
  Person,
  Problem,
  SetByAgent,
  Team,
} from "../types";
import {
  MAX_TRACE_DEPTH,
  Tree,
  answers,
  applyMove,
  applyMoveByAgent,
  dayOf,
  expectationViewOf,
  filingProblems,
  fromFiling,
  fromFilingByAgent,
  invalid,
  isDay,
  isOpen,
  numberOf,
  teamProblems,
  waitsOn,
  type MoveContext,
} from "./expectationEngine";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const same = (a: string | null | undefined, b: string | null | undefined) =>
  a != null && b != null && a.toLowerCase() === b.toLowerCase();

export interface MockExpectationData {
  expectations: Expectation[];
  teams: Team[];
}

/** The people the made-up expectations are between, beside the viewer. They are on the mock's list of people. */
export const MOCK_LEAD = "lklimek";
export const MOCK_SECOND = "shumkov";
export const MOCK_THIRD = "octo-dev";

/** The made-up expectations and teams, built around `now` for `viewer`. */
export function mockExpectationData(now: number, viewer: Login): MockExpectationData {
  const day = (offset: number) => dayOf(now + offset * DAY);
  const ago = (days: number, hours = 0) => now - days * DAY - hours * HOUR;
  const teams: Team[] = [
    { name: "mobile", title: "Mobile", lead: MOCK_LEAD, members: [MOCK_SECOND, MOCK_THIRD] },
    { name: "platform-sdk", title: "Platform SDK", lead: MOCK_SECOND, members: [] },
  ];
  const all: Expectation[] = [];
  const find = (id: ExpectationId | null) => all.find((e) => e.id === id) ?? null;

  const file = (
    by: Login,
    when: number,
    filing: Pick<NewExpectation, "what" | "expectedOf" | "due"> & Partial<NewExpectation>,
    /** The agent that set it in `by`'s name, when one did. */
    agent: SetByAgent | null = null,
  ): ExpectationId => {
    const whole: NewExpectation = { why: "", parent: null, project: null, about: [], ...filing };
    const of = whole.expectedOf;
    const context = { parent: find(whole.parent), team: of.kind === "team" ? (teams.find((t) => t.name === of.team) ?? null) : null };
    const id = `E-${all.length + 1}`;
    all.push(agent ? fromFilingByAgent(whole, id, by, agent, context, when) : fromFiling(whole, id, by, context, when));
    return id;
  };
  const move = (id: ExpectationId, who: Login, when: number, movement: Move, agent?: SetByAgent) => {
    const at = all.findIndex((e) => e.id === id);
    const context: MoveContext = {
      cause: movement.move === "explain" && movement.because?.kind === "expectation" ? find(movement.because.expectation) : null,
      decisionExists: true,
    };
    const e = all[at];
    all[at] = agent ? applyMoveByAgent(e, movement, who, agent, e.version, context, when) : applyMove(e, movement, who, e.version, context, when);
  };
  const person = (login: Login) => ({ kind: "person" as const, login });

  // The chain of three. The feature, expected of the mobile team by the viewer.
  const feature = file(viewer, ago(9), {
    what: "Post-quantum identity registration is complete on iOS.",
    why: "The 5.2 wallets cannot ship without it.",
    expectedOf: { kind: "team", team: "mobile" },
    due: day(8),
    project: "dashpay/platform",
    about: [
      { kind: "epic", repo: "dashpay/platform", number: 7005 },
      { kind: "decision", decision: "D-15" },
    ],
  });
  move(feature, MOCK_LEAD, ago(8, 6), { move: "ask", question: "Does that include the iPad layout?" });
  move(feature, viewer, ago(8), { move: "answer", text: "No, phones only." });
  move(feature, MOCK_LEAD, ago(7, 12), { move: "counter", due: day(10), reason: "The signer lands two days later than that." });
  move(feature, viewer, ago(7), { move: "accept" });
  // A part of it, which the team's lead expects of a second person, sooner.
  const signer = file(MOCK_LEAD, ago(7), {
    what: "The key signer supports the new key type.",
    why: "Registration signs with it.",
    expectedOf: person(MOCK_SECOND),
    due: day(4),
    parent: feature,
    project: "dashpay/platform",
  });
  move(signer, MOCK_SECOND, ago(6, 12), { move: "agree" });
  // A part of that, expected of a third person. Its date has passed.
  const review = file(MOCK_SECOND, ago(6, 6), {
    what: "The signer change is reviewed.",
    expectedOf: person(MOCK_THIRD),
    due: day(-2),
    parent: signer,
    project: "dashpay/platform",
  });
  move(review, MOCK_THIRD, ago(6), { move: "agree" });
  move(review, MOCK_THIRD, ago(1), {
    move: "explain",
    note: "The review waits on the choice of key type.",
    because: { kind: "decision", decision: "D-15" },
  });

  // Waits on the viewer's answer, and has for three days. An agent set it
  // in the lead's name: the row says who set it.
  file(
    MOCK_LEAD,
    ago(3),
    {
      what: "The 5.2 release notes are reviewed.",
      why: "They go to translators the week after.",
      expectedOf: person(viewer),
      due: day(7),
      project: "dashpay/platform",
    },
    { computer: `decide on ${MOCK_LEAD}'s Mac`, thread: "thr_release-notes" },
  );

  // The viewer asked; the other side offered a later date. The viewer's move.
  const rename = file(viewer, ago(2), {
    what: "The SDK's fetch rename is merged.",
    expectedOf: person(MOCK_SECOND),
    due: day(6),
    project: "dashpay/platform",
    about: [{ kind: "pullRequest", repo: "dashpay/platform", number: 6101 }],
  });
  move(rename, MOCK_SECOND, ago(0, 20),
    { move: "counter", due: day(9), reason: "The rename waits on the answer to D-12." },
    { computer: `decide on ${MOCK_SECOND}'s Mac`, thread: "thr_rename" },
  );

  // Met: reported done a day before its date, then confirmed.
  const survey = file(MOCK_SECOND, ago(20), {
    what: "The survey of quorum proofs is written up.",
    expectedOf: person(viewer),
    due: day(-4),
    project: "dashpay/platform",
    about: [{ kind: "issue", repo: "dashpay/platform", number: 5529 }],
  });
  move(survey, viewer, ago(19), { move: "agree" });
  move(survey, viewer, ago(5), { move: "deliver", note: "It is in the pull request's description." });
  move(survey, MOCK_SECOND, ago(4), { move: "confirm" });

  // Agreed by the viewer and due in two days.
  const cap = file(MOCK_LEAD, ago(5), {
    what: "The identity key cap change is ready to merge.",
    why: "The mobile build is cut from that branch.",
    expectedOf: person(viewer),
    due: day(2),
    project: "dashpay/platform",
    about: [{ kind: "pullRequest", repo: "dashpay/platform", number: 6034 }],
  });
  move(cap, viewer, ago(4, 20), { move: "agree" });

  // Declined, with the reason.
  const android = file(viewer, ago(4), {
    what: "The Android wallet uses the new signer.",
    expectedOf: person(MOCK_THIRD),
    due: day(20),
  });
  move(android, MOCK_THIRD, ago(3), { move: "decline", reason: "Android is not mine. Ask the mobile team." });

  return { expectations: all, teams };
}

/** Core's `ListExpectationsQuery::allows`. */
function allows(query: ListExpectationsQuery, e: Expectation): boolean {
  const show = query.show ?? "open";
  if (show === "open" && !isOpen(e)) return false;
  if (show === "closed" && isOpen(e)) return false;
  if (query.involves && !same(e.expectedBy, query.involves) && !same(answers(e), query.involves)) return false;
  if (query.waitsOn && !same(waitsOn(e), query.waitsOn)) return false;
  if (query.team && !(e.expectedOf.kind === "team" && e.expectedOf.team === query.team)) return false;
  if (query.parent && e.parent !== query.parent) return false;
  return true;
}

/** Core's `TeamName` rule: 1 to 39 lower-case letters, digits or hyphens, not starting or ending with a hyphen. */
const TEAM_NAME = /^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$/;
const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/;

/** What the rest of the mock hands in. */
export interface MockExpectationsDeps {
  /** The made-up data to start from. */
  data: MockExpectationData;
  viewer: Login;
  now(): number;
  /** The call's latency. */
  wait(): Promise<void>;
  /** Throws while the team's service does not answer: there is no expectation on one computer alone. */
  guard(): void;
  /** The people who may sign in, as they are now. */
  people(): Person[];
  /** True when the team's register holds this decision. */
  decisionExists(id: DecisionId): boolean;
  /** True when this key already filed a decision. */
  keyFiledADecision(key: string): boolean;
  /** The next number of the change stream. */
  nextSeq(): number;
  emit(change: DecisionsChange): void;
}

export type MockExpectationsApi = Pick<
  DecisionsApi,
  "expectations" | "expectation" | "fileExpectation" | "moveExpectation" | "traceExpectation" | "teams" | "putTeam" | "removeTeam"
> & {
  /**
   * The other side moves: the expectation's version goes up by one, as on the
   * service. `notify: false` holds back the change event, as a stream that has
   * not caught up yet.
   */
  simulateExpectationMove(id: ExpectationId, notify?: boolean): void;
};

export function createMockExpectations(deps: MockExpectationsDeps): MockExpectationsApi {
  const { viewer, now, wait, guard } = deps;
  let all: Expectation[] = deps.data.expectations;
  let teams: Team[] = deps.data.teams;
  const filedKeys = new Map<string, ExpectationId>();

  const iso = () => new Date(now()).toISOString();
  const view = (e: Expectation): ExpectationView => expectationViewOf(e, new Tree(all), viewer, now());
  const find = (id: ExpectationId): Expectation => {
    const found = all.find((e) => e.id === id);
    if (!found) throw new DecisionsError({ code: "not_found", message: `There is no expectation ${id}.` });
    return found;
  };
  const changed = (e: Expectation) =>
    deps.emit({ subject: "expectation", seq: deps.nextSeq(), at: iso(), expectation: e.id, version: e.version });
  /** Core's refusal of someone who could never answer. */
  const notOnTheList = (who: Login, field: string): Problem | null =>
    deps.people().some((p) => same(p.login, who))
      ? null
      : { field, message: `${who} is not on the list of people who may sign in, so could never answer.` };
  /** What is wrong with naming a decision from an expectation, if anything. */
  const decisionProblem = (decision: DecisionId): string | null => {
    if (decision.startsWith("L-")) {
      return `${decision} is a local decision, kept on one computer. Only a decision in the team's register can be named here.`;
    }
    return deps.decisionExists(decision) ? null : `There is no decision ${decision}.`;
  };

  return {
    async expectations(query): Promise<Page<ExpectationView>> {
      await wait();
      guard();
      const tree = new Tree(all);
      const rows = [...all]
        .sort((a, b) => numberOf(b.id) - numberOf(a.id))
        .filter((e) => allows(query, e))
        .map((e) => expectationViewOf(e, tree, viewer, now()));
      const offset = Number(query.cursor ?? 0) || 0;
      const size = Math.max(1, Math.min(200, query.limit ?? 50));
      return { items: rows.slice(offset, offset + size), nextCursor: offset + size < rows.length ? String(offset + size) : null };
    },

    async expectation(id) {
      await wait();
      guard();
      return view(find(id));
    },

    async fileExpectation(request) {
      await wait();
      guard();
      const known = filedKeys.get(request.key);
      if (known) return { expectation: view(find(known)), alreadyExisted: true };
      if (deps.keyFiledADecision(request.key)) {
        throw invalid([{ field: "key", message: "This key has already filed something else. Use a new key for an expectation." }]);
      }
      const filing = request.expectation;
      if (!isDay(filing.due)) {
        throw new DecisionsError({ code: "invalid_input", message: "The request could not be read: the date is not a day written as 2027-01-20." });
      }
      const of = filing.expectedOf;
      const team = of.kind === "team" ? (teams.find((t) => t.name === of.team) ?? null) : null;
      const parent = filing.parent ? (all.find((e) => e.id === filing.parent) ?? null) : null;
      const context = { parent, team };
      const problems = filingProblems(filing, viewer, context, now());
      if (of.kind === "person") {
        const problem = notOnTheList(of.login, "expectedOf");
        if (problem) problems.push(problem);
      }
      if (parent && new Tree(all).depth(parent.id) + 1 >= MAX_TRACE_DEPTH) {
        problems.push({
          field: "parent",
          message: `${parent.id} is already ${MAX_TRACE_DEPTH - 1} levels down. A chain of sub-expectations goes no deeper.`,
        });
      }
      filing.about.forEach((about, index) => {
        if (about.kind !== "decision") return;
        const problem = decisionProblem(about.decision);
        if (problem) problems.push({ field: `about[${index}]`, message: problem });
      });
      if (problems.length) throw invalid(problems);
      const id = `E-${Math.max(0, ...all.map((e) => numberOf(e.id))) + 1}`;
      const filed = fromFiling(filing, id, viewer, context, now());
      all = [...all, filed];
      filedKeys.set(request.key, id);
      changed(filed);
      return { expectation: view(filed), alreadyExisted: false };
    },

    async moveExpectation(id, request) {
      await wait();
      guard();
      const before = find(id);
      const { version, thread: _thread, ...movement } = request;
      const because = movement.move === "explain" ? movement.because : null;
      const context: MoveContext = {
        cause: because?.kind === "expectation" ? (all.find((e) => e.id === because.expectation) ?? null) : null,
        decisionExists: because?.kind === "decision" ? decisionProblem(because.decision) == null : false,
      };
      const moved = applyMove(before, movement, viewer, version, context, now());
      all = all.map((e) => (e.id === id ? moved : e));
      changed(moved);
      return view(moved);
    },

    async traceExpectation(id) {
      await wait();
      guard();
      const trace = new Tree(all).trace(id, dayOf(now()));
      if (!trace) throw new DecisionsError({ code: "not_found", message: `There is no expectation ${id}.` });
      return trace;
    },

    async teams() {
      await wait();
      guard();
      return [...teams].sort((a, b) => a.name.localeCompare(b.name));
    },

    async putTeam(name, request) {
      await wait();
      guard();
      if (!TEAM_NAME.test(name)) throw new DecisionsError({ code: "invalid_input", message: `"${name.slice(0, 60)}" is not a valid team name.` });
      const team: Team = { name, title: request.title.trim(), lead: request.lead, members: request.members };
      const problems = teamProblems(team);
      for (const [field, login] of [["lead", team.lead] as const, ...team.members.map((m, i) => [`members[${i}]`, m] as const)]) {
        if (!LOGIN.test(login)) problems.push({ field, message: `"${login}" is not a valid GitHub login.` });
        else {
          const problem = notOnTheList(login, field);
          if (problem) problems.push(problem);
        }
      }
      if (problems.length) throw invalid(problems);
      teams = teams.some((t) => t.name === name) ? teams.map((t) => (t.name === name ? team : t)) : [...teams, team];
      return team;
    },

    async removeTeam(name) {
      await wait();
      guard();
      if (!teams.some((t) => t.name === name)) throw new DecisionsError({ code: "not_found", message: `There is no team named ${name}.` });
      teams = teams.filter((t) => t.name !== name);
    },

    simulateExpectationMove(id, notify = true) {
      const e = all.find((x) => x.id === id);
      if (!e) return;
      const next = { ...e, version: e.version + 1, updatedAt: iso() };
      all = all.map((x) => (x.id === id ? next : x));
      if (notify) changed(next);
    },
  };
}
