// The roadmap in the mock backend: made-up data, kept in memory, and the
// calls of the contract over it. Every rule is `roadmapEngine.ts`, the mock's
// copy of core's; this file only looks up what those rules ask about across
// records (whether the category exists, whether another epic has the GitHub
// issue or the item, whether a decision, question or expectation that is
// joined exists), as the register's engine does, and announces each change.
//
// The made-up data is made and changed through the rules, step by step, so it
// can only hold what the real register could hold: three categories (one of
// them "PQAI"), and eight epics. Most were imported from a GitHub epic issue
// and still show what was last seen of it; one was made by the automatic
// grouping ("Segwit", in PQAI); one was made by the viewer by hand; one is
// done. Between them they hold an item of every kind, and the decisions,
// questions and expectations in their way are the mock's own. Some have
// areas a person set and the rest are guessed from their project; an app has
// reported where some of their issues and pull requests stand, and not
// others, so the progress lines show every state.
//
// The automatic grouping is here too. "Segwit" was made by a finished
// grouping run, and the data holds that run as the register would store it
// (a test replays it through the rules and holds the two to each other).
// "Group now" starts another run and applies a small made-up report, so the
// screen can be seen changing. The rules for that are `groupingEngine.ts`,
// the mock's copy of core's, loaded when a run is first started. No thread is
// started anywhere: the mock has no T3 Code and no GitHub.

import { DecisionsError, type DecisionsApi } from "../api";
import type {
  Category,
  CategoryName,
  Decision,
  DecisionsChange,
  Epic,
  EpicChange,
  EpicId,
  EpicItem,
  EpicItemReport,
  EpicObserved,
  EpicView,
  Expectation,
  GroupingCandidate,
  GroupingInput,
  GroupingReport,
  GroupingRun,
  IssueRef,
  LastGrouping,
  Login,
  NewEpic,
  Problem,
  Question,
  RoadmapSource,
  Sighting,
} from "../types";
import { invalid } from "./expectationEngine";
import {
  anchoredTo,
  applyEpicChanges,
  categoryProblem,
  categoryRemoved,
  epicFromIssue,
  epicFromNew,
  epicNumber,
  holderOf,
  isCategoryName,
  itemReportProblems,
  joinAmong,
  joinItem,
  lastGroupingOf,
  leaveItem,
  observedProblems,
  putCategory,
  noLaterThan,
  reportSighting,
  roadmapViewOf,
  seeIssue,
  seeItem,
  MAX_EPIC_ISSUE_REPORTS,
  type RoadmapWorld,
} from "./roadmapEngine";
import { oneEpicViewOf } from "./slipEngine";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const REPO = "dashpay/platform";

/** What an app reports of one epic issue: core's `EpicIssueReport`. */
export interface MockEpicIssueReport extends IssueRef {
  title: string;
  open: boolean;
  milestone: string | null;
  subIssues: { total: number; done: number } | null;
  url: string;
  observedAt: string;
}

/** The device the mock's own computer is known as, and its name. */
export const MOCK_DEVICE = "dev_mock";
export const MOCK_COMPUTER = "This Mac";
/** The thread a made-up grouping run names. No such thread exists. */
export const MOCK_THREAD = "thr_mock_grouping";
export const MOCK_MODEL = "claude-fable-5-2";
/** The rules of a grouping run, loaded when one is first started. */
const groupingRules = () => import("./groupingEngine");

/**
 * What GitHub offers the mock for grouping: open issues and pull requests of
 * the project's own people. The first six were grouped by the seeded run.
 */
export const MOCK_OFFERED: readonly GroupingCandidate[] = [
  { ref: `${REPO}#7130`, kind: "issue", title: "Segwit: witness commitment in the block header", labels: ["consensus"], milestone: "v5.2", project: REPO },
  { ref: `${REPO}#7131`, kind: "issue", title: "Segwit: fee rules for witness data", labels: ["consensus"], milestone: "v5.2", project: REPO },
  { ref: `${REPO}#6140`, kind: "pullRequest", title: "feat(segwit): witness serialization", labels: [], milestone: "v5.2", project: REPO },
  { ref: `${REPO}#7170`, kind: "issue", title: "Wallet backups: export format", labels: ["wallet"], milestone: null, project: REPO },
  { ref: `${REPO}#7171`, kind: "issue", title: "Wallet backups: restore on a new phone", labels: ["wallet"], milestone: null, project: REPO },
  { ref: `${REPO}#6160`, kind: "pullRequest", title: "feat(wallet): encrypted backup file", labels: ["wallet"], milestone: null, project: REPO },
  { ref: `${REPO}#7180`, kind: "issue", title: "Token distribution: pre-programmed schedule", labels: ["tokens"], milestone: "v6.0", project: REPO },
  { ref: `${REPO}#7200`, kind: "issue", title: "Identity key rotation: grace period", labels: ["identity"], milestone: null, project: REPO },
  { ref: `${REPO}#7201`, kind: "issue", title: "Identity key rotation: wallet prompts", labels: ["identity"], milestone: null, project: REPO },
  { ref: `${REPO}#6170`, kind: "pullRequest", title: "feat(identity): rotate keys in one transition", labels: ["identity"], milestone: null, project: REPO },
  { ref: `${REPO}#7190`, kind: "issue", title: "Flaky test in drive-abci", labels: ["tests"], milestone: null, project: REPO },
  { ref: `${REPO}#7191`, kind: "issue", title: "Update the contributing guide", labels: ["docs"], milestone: null, project: REPO },
];
/** How many issues and pull requests the mock's GitHub leaves out as written by someone outside the project. */
export const MOCK_UNTRUSTED = 3;

/** The candidates the seeded run's thread was given: the three it grouped, and two it left alone. */
export const MOCK_SEEDED_OFFERED: readonly GroupingCandidate[] = [...MOCK_OFFERED.slice(0, 3), ...MOCK_OFFERED.slice(10)];

/** The report the seeded run's thread returned. */
export const MOCK_SEEDED_REPORT: GroupingReport = {
  newCategories: [],
  newEpics: [
    {
      key: "segwit",
      title: "Segwit",
      summary: "Witness data kept apart from the transaction, grouped from the issues that mention it.",
      category: "pqai",
      project: REPO,
    },
  ],
  joins: [`${REPO}#7130`, `${REPO}#7131`, `${REPO}#6140`].map((item) => ({ epic: "segwit", item })),
  categoriesSet: [],
  areasSet: [],
  leftAlone: 2,
  notes: "Three items about Segwit made one new epic. The flaky test and the contributing guide fit no epic.",
};

/** How long before it finished the seeded run started. */
export const MOCK_SEEDED_RUN_MS = 12 * 60_000;

/**
 * The finished run that made `segwit`, as the register stores one: what the
 * rules give for `MOCK_SEEDED_REPORT` over the roadmap as it was then.
 * Written out here so that reading the roadmap does not load the rules; a
 * test replays it through them and fails when the two differ.
 */
function seededRun(categories: readonly Category[], epicsThen: readonly Epic[], segwit: EpicId, finished: number): GroupingRun {
  const at = (ms: number) => new Date(ms).toISOString();
  const started = finished - MOCK_SEEDED_RUN_MS;
  return {
    id: "g_1",
    startedBy: "lklimek",
    requestedByPerson: false,
    startedAt: at(started),
    claim: { device: "dev_lklimek", computer: "lklimek's Mac Studio", claimedAt: at(started), expiresAt: at(started + 3 * HOUR) },
    state: {
      state: "done",
      outcome: {
        categoriesMade: [],
        epicsMade: [segwit],
        joined: 3,
        categoriesSet: 0,
        areasSet: 0,
        leftAlone: MOCK_SEEDED_REPORT.leftAlone,
        skipped: {
          held: 0,
          takenOut: 0,
          inAnotherEpic: 0,
          alreadyThere: 0,
          closedEpic: 0,
          joinedTwice: 0,
          unknownCategory: 0,
          unknownProject: 0,
          refused: 0,
          areasSet: 0,
        },
      },
      notes: MOCK_SEEDED_REPORT.notes,
      finishedAt: at(finished),
    },
    thread: MOCK_THREAD,
    model: MOCK_MODEL,
    noThread: false,
    input: {
      categories: categories.map((category) => ({ name: category.name, title: category.title, summary: category.summary })),
      epics: epicsThen.map((epic) => ({
        id: epic.id,
        title: epic.title,
        summary: epic.summary,
        category: epic.category,
        project: epic.project,
        areas: epic.areas ?? [],
        state: epic.state.state,
        items: epic.items.length,
        examples: [],
      })),
      candidates: MOCK_SEEDED_OFFERED.map((candidate) => ({ ...candidate })),
      leftOutCount: 0,
      untrustedCount: MOCK_UNTRUSTED,
    },
  };
}

/**
 * The small report "Group now" applies in the mock: what a thread might
 * return for `input`. It names only candidates of the input, so it is a
 * report the rules take whatever was grouped before.
 */
export function mockGroupingReport(input: GroupingInput, ids: { backups: EpicId; tokens: EpicId }): GroupingReport {
  const offered = new Set(input.candidates.map((candidate) => candidate.ref));
  const open = new Set(input.epics.filter((epic) => epic.state === "open").map((epic) => epic.id));
  const joins: GroupingReport["joins"] = [];
  const join = (epic: string, ...refs: string[]) => {
    for (const ref of refs) if (offered.has(ref)) joins.push({ epic, item: ref });
  };
  if (open.has(ids.backups)) join(ids.backups, `${REPO}#7170`, `${REPO}#7171`, `${REPO}#6160`);
  if (open.has(ids.tokens)) join(ids.tokens, `${REPO}#7180`);
  const rotation = [`${REPO}#7200`, `${REPO}#7201`, `${REPO}#6170`];
  // A new epic only when three candidates clearly belong together.
  const makeRotation = rotation.every((ref) => offered.has(ref));
  if (makeRotation) join("key-rotation", ...rotation);
  // The token rules are Platform work, when nobody gave that epic areas yet.
  const tokens = input.epics.find((epic) => epic.id === ids.tokens);
  const areasSet = tokens && tokens.areas.length === 0 ? [{ epic: ids.tokens, areas: ["platform"] }] : [];
  return {
    newCategories: [],
    newEpics: makeRotation
      ? [
          {
            key: "key-rotation",
            title: "Identity key rotation",
            summary: "Replacing an identity's keys without losing the identity.",
            category: input.categories.some((category) => category.name === "pqai") ? "pqai" : "",
            project: REPO,
          },
        ]
      : [],
    joins,
    categoriesSet: [],
    areasSet,
    leftAlone: input.candidates.length - joins.length,
    notes: makeRotation
      ? "Three items about rotating identity keys made one new epic. The flaky test and the contributing guide fit no epic."
      : "Nothing new belonged together. What fits no epic was left alone.",
  };
}

export interface MockRoadmapData {
  categories: Category[];
  epics: Epic[];
  /** The runs of the automatic grouping, oldest first. None when left out. */
  groupingRuns?: GroupingRun[];
}

const issue = (number: number): EpicItem => ({ kind: "issue", repo: REPO, number });
const pullRequest = (number: number): EpicItem => ({ kind: "pullRequest", repo: REPO, number });
const MACHINE: RoadmapSource = { kind: "machine" };

/** The made-up roadmap, built around `now` for `viewer`. */
export function mockRoadmapData(now: number, viewer: Login): MockRoadmapData {
  const ago = (days: number, hours = 0) => now - days * DAY - hours * HOUR;
  const me: RoadmapSource = { kind: "person", login: viewer };
  const other: RoadmapSource = { kind: "person", login: "lklimek" };
  const epics: Epic[] = [];
  const next = () => `R-${epics.length + 1}`;

  const categories: Category[] = [
    putCategory(null, "pqai", "PQAI", "Post-quantum cryptography and what the AI agents build.", me, ago(12)),
    putCategory(null, "wallets", "Wallets", "What the mobile and desktop wallets need from the platform.", other, ago(12)),
    putCategory(null, "core-platform", "Core platform", null, me, ago(11)),
  ];

  const seen = (number: number, title: string, when: number, extra: Partial<EpicObserved> = {}): EpicObserved => ({
    title,
    open: true,
    milestone: null,
    subIssues: null,
    url: `https://github.com/${REPO}/issues/${number}`,
    observedAt: new Date(when).toISOString(),
    ...extra,
  });
  /** The import: the epic of a GitHub epic issue an app saw. */
  const imported = (number: number, title: string, when: number, extra: Partial<EpicObserved> = {}): EpicId => {
    const id = next();
    epics.push(epicFromIssue({ repo: REPO, number }, seen(number, title, when, extra), id, when));
    return id;
  };
  const at = (id: EpicId) => epics.findIndex((epic) => epic.id === id);
  const change = (id: EpicId, by: RoadmapSource, when: number, changes: EpicChange[]) => {
    epics[at(id)] = applyEpicChanges(epics[at(id)], changes, by, epics[at(id)].version, when).epic;
  };
  const join = (id: EpicId, by: RoadmapSource, when: number, ...items: EpicItem[]) => {
    for (const item of items) epics[at(id)] = joinItem(epics[at(id)], item, by, epics[at(id)].version, when).epic;
  };
  /** What an app saw of an issue or a pull request of an epic. */
  const sighted = (id: EpicId, item: EpicItem, title: string, state: Sighting["state"], when: number) => {
    const closedAt = state === "open" ? null : new Date(when - 2 * HOUR).toISOString();
    epics[at(id)] = seeItem(epics[at(id)], item, { title, state, closedAt, observedAt: new Date(when).toISOString() }).epic;
  };

  // Imported, then put in PQAI by the viewer. D-12, a question and an
  // expectation name its GitHub issue, and D-15 was joined by hand: all four
  // are in its way, and the expectation is at risk.
  const keys = imported(7005, "Epic: post-quantum identity keys", ago(10), { milestone: "v5.2", subIssues: { total: 8, done: 3 } });
  change(keys, me, ago(9), [
    { field: "category", value: "pqai" },
    { field: "summary", value: "Identity keys that stay safe against a quantum computer, from the protocol to the wallets." },
  ]);
  join(keys, MACHINE, ago(8), issue(7101), issue(7102), pullRequest(6101));
  join(keys, me, ago(7), { kind: "decision", decision: "D-15" }, pullRequest(6034));
  change(keys, me, ago(7), [{ field: "areas", value: ["platform", "mobile"] }]);
  sighted(keys, pullRequest(6101), "feat(identity): hybrid signer for identity keys", "merged", ago(2));
  sighted(keys, issue(7101), "Identity keys: key type registry", "completed", ago(2));
  sighted(keys, issue(7102), "Identity keys: wallet migration", "open", ago(1));

  // Imported. D-14 blocks its GitHub issue.
  const service = imported(7017, "Epic: the decisions service", ago(10), { milestone: "v5.2", subIssues: { total: 5, done: 4 } });
  change(service, other, ago(9), [{ field: "category", value: "core-platform" }]);
  join(service, MACHINE, ago(8), issue(7110));
  sighted(service, issue(7110), "Decisions service: deploy on EC2", "completed", ago(3));

  // Imported. Its issue was closed on GitHub since: that is noted, and the
  // epic stays open until a person closes it.
  const proofs = imported(7016, "Epic: proofs for every query", ago(10), { milestone: "v5.1", subIssues: { total: 6, done: 6 } });
  change(proofs, me, ago(6), [
    { field: "category", value: "core-platform" },
    { field: "state", value: "open" },
  ]);
  epics[at(proofs)] = seeIssue(
    epics[at(proofs)],
    seen(7016, "Epic: proofs for every query", ago(1), { open: false, milestone: "v5.1", subIssues: { total: 6, done: 6 } }),
  ).epic;

  // Imported from an issue that was already closed: done.
  const withdrawals = imported(7008, "Epic: shielded withdrawals", ago(10), { open: false, milestone: "v5.0", subIssues: { total: 4, done: 4 } });
  change(withdrawals, other, ago(9), [
    { field: "category", value: "wallets" },
    { field: "areas", value: ["platform", "core"] },
  ]);

  // Made by the automatic grouping, which also put it in PQAI and joined
  // what belongs to it: one finished run on a teammate's computer.
  const before = epics.map((epic) => ({ ...epic }));
  const segwit = next();
  epics.push(
    epicFromNew(
      { title: "Segwit", summary: "Witness data kept apart from the transaction, grouped from the issues that mention it.", category: "pqai", project: REPO },
      segwit,
      MACHINE,
      ago(4),
    ),
  );
  join(segwit, MACHINE, ago(4), issue(7130), issue(7131), pullRequest(6140));
  sighted(segwit, pullRequest(6140), "feat(segwit): witness serialization", "merged", ago(1));
  sighted(segwit, issue(7131), "Segwit: fee rules for witness data", "notPlanned", ago(1));
  const groupingRuns: GroupingRun[] = [seededRun(categories, before, segwit, ago(4))];

  // Made by the viewer by hand, with no GitHub issue, and planned by them for
  // Platform v5.3. A question and an expectation were joined to it, and both
  // are still open.
  const backups = next();
  epics.push(
    epicFromNew(
      { title: "Wallet backups that survive a lost phone", summary: "What a person needs to get their wallet back.", category: "wallets", release: "Platform v5.3" },
      backups,
      me,
      ago(3),
    ),
  );
  join(backups, me, ago(3), { kind: "question", question: "Q-1" }, { kind: "expectation", expectation: "E-4" }, issue(7150));
  change(backups, me, ago(3), [{ field: "areas", value: ["mobile"] }]);

  // Two more imports: one in a category with a milestone, one in none.
  const tokens = imported(7011, "Epic: token distribution rules", ago(10), { milestone: "v6.0" });
  change(tokens, other, ago(9), [{ field: "category", value: "core-platform" }]);
  imported(7020, "Epic: contract migrations", ago(2), { subIssues: { total: 3, done: 0 } });

  return { categories, epics, groupingRuns };
}

/** What the rest of the mock hands in. */
export interface MockRoadmapDeps {
  /** The made-up data to start from. */
  data: MockRoadmapData;
  viewer: Login;
  now(): number;
  /** The call's latency. */
  wait(): Promise<void>;
  /** Throws while the team's service does not answer: there is no roadmap on one computer alone. */
  guard(): void;
  /** Every decision the mock holds, as it is now. */
  decisions(): Decision[];
  /** Every question, as it is now. */
  questions(): Promise<Question[]>;
  /** Every expectation, as it is now. */
  expectations(): Promise<Expectation[]>;
  /** True when this key already filed something else. */
  keyFiledSomethingElse(key: string): boolean;
  /** The next number of the change stream. */
  nextSeq(): number;
  emit(change: DecisionsChange): void;
}

export type MockRoadmapApi = Pick<
  DecisionsApi,
  "roadmap" | "epic" | "createEpic" | "updateEpic" | "joinEpic" | "leaveEpic" | "putCategory" | "removeCategory"
> & {
  /**
   * Someone else changes the epic: its version goes up by one, as on the
   * service. `notify: false` holds back the change event, as a stream that has
   * not caught up yet.
   */
  simulateEpicEdit(id: EpicId, notify?: boolean): void;
  /** An app reports the epic issues it saw on GitHub: core's `reportEpicIssues`. */
  reportEpicIssues(issues: MockEpicIssueReport[]): Promise<{ created: EpicId[]; changed: EpicId[] }>;
  /** An app reports where the issues and pull requests of epics stand on GitHub: core's `reportEpicItems`. */
  reportEpicItems(items: EpicItemReport[]): Promise<{ changed: EpicId[] }>;
  /** The automatic grouping joins an item: skipped when a person took it out. */
  joinAsMachine(id: EpicId, item: EpicItem): Promise<{ epic: EpicView; skipped: string | null }>;
  /**
   * "Group now": this computer takes a grouping run, as the person asked. The
   * rules say whether one may start. With `finish` the made-up report is
   * applied at once; without it the run stays in flight until
   * `finishGrouping` or `failGrouping`.
   */
  groupNow(finish?: boolean): Promise<LastGrouping>;
  /** The run in flight ends with the made-up report applied, or with `report` when one is given. */
  finishGrouping(report?: GroupingReport): Promise<LastGrouping>;
  /** The run in flight fails with this sentence. Nothing of the roadmap changes. */
  failGrouping(error: string): Promise<LastGrouping>;
  /** A run starts by itself on a teammate's computer, as one does every 20 hours. */
  groupElsewhere(startedBy: Login, computer: string): Promise<LastGrouping>;
};

export function createMockRoadmap(deps: MockRoadmapDeps): MockRoadmapApi {
  const { viewer, now, wait, guard } = deps;
  let epics: Epic[] = deps.data.epics;
  let categories: Category[] = deps.data.categories;
  let runs: GroupingRun[] = deps.data.groupingRuns ?? [];
  const latestRun = (): GroupingRun | null => runs[runs.length - 1] ?? null;
  const keepRun = (run: GroupingRun) => {
    runs = runs.map((held) => (held.id === run.id ? run : held));
  };
  const lastGrouping = (): LastGrouping | null => {
    const latest = latestRun();
    return latest ? lastGroupingOf(latest, now()) : null;
  };
  /** Core's `claimGrouping`, with the mock's own stand-in for what an app read from GitHub. */
  const claim = async (startedBy: Login, device: string, computer: string, byPerson: boolean): Promise<GroupingRun> => {
    const rules = await groupingRules();
    const latest = latestRun();
    rules.checkStart(latest, byPerson, now());
    const input = rules.inputOf(categories, epics, MOCK_OFFERED, MOCK_UNTRUSTED);
    const run = rules.startRun(`g_${runs.length + 1}`, startedBy, device, computer, byPerson, input, now());
    // Only once the new run is certain: a run whose computer went away is over.
    if (latest) keepRun(rules.giveUpIfExpired(latest, now()));
    runs = [...runs, run];
    return run;
  };
  const inFlight = (): GroupingRun => {
    const latest = latestRun();
    if (!latest || latest.state.state !== "running") {
      throw new DecisionsError({ code: "invalid_transition", message: "This grouping run is already over." });
    }
    return latest;
  };
  /** Core's `completeGrouping`: the report is checked against the run's input, then applied as the machine. */
  const complete = async (run: GroupingRun, report: GroupingReport): Promise<GroupingRun> => {
    const rules = await groupingRules();
    const steps = rules.reportSteps(report, run.input);
    const first = Math.max(0, ...epics.map((epic) => epicNumber(epic.id))) + 1;
    const applied = rules.applySteps(steps, categories, epics, first, report.leftAlone, now());
    const done = rules.finishRun(run, run.claim.device, applied.outcome, report.notes, MOCK_THREAD, MOCK_MODEL, now());
    categories = applied.categories;
    epics = applied.epics;
    keepRun(done);
    return done;
  };
  const filedKeys = new Map<string, EpicId>();
  /** The GitHub issues an app has reported: each makes an epic once. */
  const importedIssues = new Set<string>(epics.filter((epic) => epic.madeBy.kind === "import" && epic.anchor).map((epic) => key(epic.anchor!)));
  const me: RoadmapSource = { kind: "person", login: viewer };

  function key(ref: IssueRef): string {
    return `${ref.repo.toLowerCase()}#${ref.number}`;
  }
  const iso = () => new Date(now()).toISOString();
  const world = async (): Promise<RoadmapWorld> => {
    const [questions, expectations] = await Promise.all([deps.questions(), deps.expectations()]);
    return { decisions: deps.decisions(), questions, expectations };
  };
  const find = (id: EpicId): Epic => {
    const found = epics.find((epic) => epic.id === id);
    if (!found) throw new DecisionsError({ code: "not_found", message: `There is no epic ${id}.` });
    return found;
  };
  /** An answer about one epic: core's `EpicView::one`, with why it slipped. */
  const view = async (id: EpicId): Promise<EpicView> => oneEpicViewOf(find(id), await world(), now());
  const changed = () => deps.emit({ subject: "roadmap", seq: deps.nextSeq(), at: iso() });
  const store = (epic: Epic) => {
    epics = epics.map((held) => (held.id === epic.id ? epic : held));
  };
  /** What the lookups across records find wrong with this category and this GitHub issue. */
  const placingProblems = (category: CategoryName | null | undefined, anchor: IssueRef | null | undefined, except: EpicId | null): Problem[] => {
    const problems: Problem[] = [];
    const missing = categoryProblem(category, categories);
    if (missing) problems.push(missing);
    const taken = anchor ? anchoredTo(epics, anchor, except) : null;
    if (anchor && taken) {
      problems.push({ field: "anchor", message: `Epic ${taken.id} is already the GitHub issue ${anchor.repo}#${anchor.number}.` });
    }
    return problems;
  };
  /** Runs a rule and adds the lookups' problems to the ones it finds, so every problem is named at once. */
  const withProblems = <T>(extra: Problem[], rule: () => T): T => {
    let result: T;
    try {
      result = rule();
    } catch (e) {
      if (e instanceof DecisionsError && e.code === "invalid_input" && extra.length) throw invalid([...e.problems, ...extra]);
      throw e;
    }
    if (extra.length) throw invalid(extra);
    return result;
  };
  /** A decision, a question or an expectation that is joined has to be one the register holds. */
  const itemProblem = async (item: EpicItem): Promise<string | null> => {
    if (item.kind === "decision") {
      if (item.decision.startsWith("L-")) {
        return `${item.decision} is a local decision, kept on one computer. Only a decision in the team's register can be named here.`;
      }
      return deps.decisions().some((d) => d.id === item.decision) ? null : `There is no decision ${item.decision}.`;
    }
    if (item.kind === "question") {
      return (await deps.questions()).some((q) => q.id === item.question) ? null : `There is no question ${item.question}.`;
    }
    if (item.kind === "expectation") {
      return (await deps.expectations()).some((e) => e.id === item.expectation) ? null : `There is no expectation ${item.expectation}.`;
    }
    return null;
  };
  const join = async (id: EpicId, item: EpicItem, by: RoadmapSource, version: number, moveHere: boolean) => {
    const target = find(id);
    if (target.version !== version) joinItem(target, item, by, version, now());
    const problem = await itemProblem(item);
    if (problem) throw invalid([{ field: "item", message: problem }]);
    const joined = joinAmong(epics, id, item, by, version, moveHere, now());
    if (!joined.skipped) {
      epics = joined.epics;
      changed();
    }
    return joined;
  };

  return {
    async roadmap(query) {
      await wait();
      guard();
      return roadmapViewOf(categories, epics, query.show ?? "open", await world(), now(), lastGrouping(), query.area ?? null, query.detail ? viewer : null, query.releases ? { category: query.category ?? null } : null);
    },

    async epic(id) {
      await wait();
      guard();
      return view(id);
    },

    async createEpic(request) {
      await wait();
      guard();
      const before = filedKeys.get(request.key);
      if (before) return { epic: await view(before), alreadyExisted: true };
      if (deps.keyFiledSomethingElse(request.key)) {
        throw invalid([{ field: "key", message: "This key has already filed something else. Use a new key for an epic." }]);
      }
      const fresh: NewEpic = request.epic;
      const id = `R-${Math.max(0, ...epics.map((epic) => epicNumber(epic.id))) + 1}`;
      const epic = withProblems(placingProblems(fresh.category, fresh.anchor, null), () => epicFromNew(fresh, id, me, now()));
      epics = [...epics, epic];
      filedKeys.set(request.key, id);
      changed();
      return { epic: await view(id), alreadyExisted: false };
    },

    async updateEpic(id, request) {
      await wait();
      guard();
      const epic = find(id);
      // The version first, as the register checks it.
      if (epic.version !== request.version) applyEpicChanges(epic, request.changes, me, request.version, now());
      const extra: Problem[] = [];
      for (const change of request.changes) {
        if (change.field === "category") extra.push(...placingProblems(change.value, null, id));
        if (change.field === "anchor") extra.push(...placingProblems(null, change.value, id));
      }
      const applied = withProblems(extra, () => applyEpicChanges(epic, request.changes, me, request.version, now()));
      store(applied.epic);
      changed();
      return { epic: await view(id), skipped: applied.skipped };
    },

    async joinEpic(id, request) {
      await wait();
      guard();
      const joined = await join(id, request.item, me, request.version, request.move === true);
      return { epic: await view(id), skipped: joined.skipped, movedFrom: joined.movedFrom };
    },

    async leaveEpic(id, request) {
      await wait();
      guard();
      store(leaveItem(find(id), request.item, me, request.version, now()).epic);
      changed();
      return view(id);
    },

    async putCategory(name, request) {
      await wait();
      guard();
      if (!isCategoryName(name)) {
        throw new DecisionsError({ code: "invalid_input", message: `"${name}" is not a valid category name.` });
      }
      const existing = categories.find((category) => category.name === name) ?? null;
      const category = putCategory(existing, name, request.title, request.summary, me, now());
      categories = existing ? categories.map((held) => (held.name === name ? category : held)) : [...categories, category];
      changed();
      return category;
    },

    async removeCategory(name) {
      await wait();
      guard();
      if (!categories.some((category) => category.name === name)) {
        throw new DecisionsError({ code: "not_found", message: `There is no category named ${name}.` });
      }
      categories = categories.filter((category) => category.name !== name);
      // Nothing is refused because it still has epics: they are in none after.
      epics = epics.map((epic) => categoryRemoved(epic, name, now()) ?? epic);
      changed();
    },

    simulateEpicEdit(id, notify = true) {
      const epic = epics.find((held) => held.id === id);
      if (!epic) return;
      store({ ...epic, version: epic.version + 1, updatedAt: iso() });
      if (notify) changed();
    },

    async reportEpicIssues(issues) {
      await wait();
      guard();
      const problems: Problem[] = [];
      if (issues.length > MAX_EPIC_ISSUE_REPORTS) {
        problems.push({ field: "issues", message: `There are ${issues.length} issues in this report; the most is ${MAX_EPIC_ISSUE_REPORTS}.` });
      }
      const sight = (report: MockEpicIssueReport): EpicObserved => ({
        title: report.title.trim(),
        open: report.open,
        milestone: report.milestone?.trim() || null,
        subIssues: report.subIssues,
        url: report.url.trim(),
        observedAt: report.observedAt,
      });
      issues.forEach((report, index) => {
        const field = `issues[${index}]`;
        if (report.number === 0) problems.push({ field: `${field}.number`, message: "The number must be above zero." });
        problems.push(...observedProblems(sight(report), field));
        if (issues.slice(0, index).some((earlier) => key(earlier) === key(report))) {
          problems.push({ field, message: `Issue ${report.repo}#${report.number} is listed twice.` });
        }
      });
      if (problems.length) throw invalid(problems);
      const created: EpicId[] = [];
      const noted: EpicId[] = [];
      for (const report of issues) {
        const anchor: IssueRef = { repo: report.repo, number: report.number };
        const held = anchoredTo(epics, anchor, null);
        // Kept as seen no later than now: the app's clock may run ahead.
        if (held) {
          const seen = seeIssue(held, noLaterThan(sight(report), now()));
          if (seen.changed) {
            store(seen.epic);
            noted.push(held.id);
          }
        } else if (!importedIssues.has(key(anchor))) {
          // Each issue makes its epic once. After that the epic is its own record.
          const id = `R-${Math.max(0, ...epics.map((epic) => epicNumber(epic.id))) + 1}`;
          epics = [...epics, epicFromIssue(anchor, noLaterThan(sight(report), now()), id, now())];
          created.push(id);
        }
        importedIssues.add(key(anchor));
      }
      // Announced only when something a screen shows changed.
      if (created.length || noted.length) changed();
      return { created, changed: noted };
    },

    async reportEpicItems(items) {
      await wait();
      guard();
      const problems = itemReportProblems(items);
      if (problems.length) throw invalid(problems);
      const noted: EpicId[] = [];
      for (const report of items) {
        // An item in no epic (taken out since) is passed over.
        const holder = holderOf(epics, report.item, "");
        if (!holder) continue;
        // Kept as seen no later than now: the app's clock may run ahead.
        const seen = seeItem(holder, report.item, noLaterThan(reportSighting(report), now()));
        if (seen.changed) {
          store(seen.epic);
          if (!noted.includes(holder.id)) noted.push(holder.id);
        }
      }
      // Announced only when something a screen shows changed.
      if (noted.length) changed();
      return { changed: noted };
    },

    async joinAsMachine(id, item) {
      const joined = await join(id, item, MACHINE, find(id).version, false);
      return { epic: await view(id), skipped: joined.skipped?.reason ?? null };
    },

    async groupNow(finish = true) {
      await wait();
      guard();
      const run = await claim(viewer, MOCK_DEVICE, MOCK_COMPUTER, true);
      changed();
      if (finish) {
        await complete(run, mockGroupingReport(run.input, MOCK_GROUPING_TARGETS));
        changed();
      }
      return lastGroupingOf(latestRun() ?? run, now());
    },

    async finishGrouping(report) {
      const run = inFlight();
      const done = await complete(run, report ?? mockGroupingReport(run.input, MOCK_GROUPING_TARGETS));
      changed();
      return lastGroupingOf(done, now());
    },

    async failGrouping(error) {
      const run = inFlight();
      const failed = (await groupingRules()).failRun(run, run.claim.device, error, MOCK_THREAD, now());
      keepRun(failed);
      changed();
      return lastGroupingOf(failed, now());
    },

    async groupElsewhere(startedBy, computer) {
      const run = await claim(startedBy, `dev_${startedBy}`, computer, false);
      changed();
      return lastGroupingOf(run, now());
    },
  };
}

/** The epics the mock's made-up report joins to. */
const MOCK_GROUPING_TARGETS = { backups: "R-6", tokens: "R-7" } as const;

/** The ids a test can name without reading the made-up data first. */
export const MOCK_EPICS = {
  /** Imported, in PQAI, with two decisions, a question and an expectation in its way. */
  keys: "R-1",
  /** Imported, with one decision in its way. */
  service: "R-2",
  /** Imported; closed on GitHub, and still open: only a person closes an epic. */
  proofs: "R-3",
  /** Imported from a closed issue: done. */
  withdrawals: "R-4",
  /** Made by the automatic grouping. */
  segwit: "R-5",
  /** Made by the viewer by hand. */
  backups: "R-6",
  /** Imported, in a category. */
  tokens: "R-7",
  /** Imported, in no category. */
  migrations: "R-8",
} as const satisfies Record<string, EpicId>;
