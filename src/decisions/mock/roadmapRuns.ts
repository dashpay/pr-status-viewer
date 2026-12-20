// The mock's runs of roadmap jobs ("What's left?"): the calls, on the rules
// in `roadmapRunEngine.ts`, and a made-up answer about the category PQAI.
// Loaded on first use, a chunk of its own.
//
// In a browser (`simulateRunner`), a run the viewer asks for in the app is
// taken by "this computer" a moment later and answered a few seconds after
// that, while the runner's two switches are on, so the screen can be seen
// changing. On the web page, or with a switch off, it waits, as it would for
// the person's own computer. Tests take, answer, fail and stop runs by hand.

import { DecisionsError } from "../api";
import type {
  AskRoadmapRunRequest,
  AskRoadmapRunResponse,
  DecisionsChange,
  ListRoadmapRunsQuery,
  Login,
  RoadmapRun,
  RoadmapRunView,
  RunnerSettings,
  ScopeRuns,
  WhatsLeftInput,
  WhatsLeftReport,
} from "../types";
import {
  acceptReport,
  askRun,
  buildInput,
  claimRun,
  failRun,
  finishRun,
  giveUpIfExpired,
  lastAnswer,
  openRun,
  runViewOf,
  sameLogin,
  scopeRunsList,
  scopeTarget,
  stopRun,
  type RunWorld,
} from "./roadmapRunEngine";

/** The device and computer the mock's runner takes a run as. */
export const MOCK_RUN_DEVICE = "dev_mock";
export const MOCK_RUN_COMPUTER = "This Mac";
export const MOCK_RUN_MODEL = "claude-opus-5-5";
/** How long the made-up computer takes to pick a run up, and to answer it, in a browser. */
const MOCK_TAKE_MS = 1500;
const MOCK_ANSWER_MS = 5000;
const MOCK_SHA = "0123456789abcdef0123456789abcdef01234567";

export interface MockRunsDeps {
  viewer: Login;
  mode: "app" | "web";
  now(): number;
  wait(): Promise<void>;
  guard(): void;
  /** The records the run's input is built from, as they are now. */
  world(): Promise<RunWorld>;
  runner(): RunnerSettings;
  simulateRunner: boolean;
  /** Start with the made-up answer about PQAI. */
  seeded: boolean;
  nextSeq(): number;
  emit(change: DecisionsChange): void;
}

export interface MockRunsApi {
  askRoadmapRun(request: AskRoadmapRunRequest): Promise<AskRoadmapRunResponse>;
  roadmapRuns(query: ListRoadmapRunsQuery): Promise<ScopeRuns[]>;
  roadmapRun(id: string): Promise<RoadmapRunView>;
  stopRoadmapRun(id: string): Promise<RoadmapRunView>;
  /** A computer of the viewer's takes the run: core's `claimRoadmapRun`. */
  takeRun(id: string): Promise<RoadmapRunView>;
  /** Its thread answers with `report`, or with a made-up one: core's `completeRoadmapRun`. */
  answerRun(id: string, report?: WhatsLeftReport): Promise<RoadmapRunView>;
  /** It fails with this sentence: core's `failRoadmapRun`. */
  failTheRun(id: string, error: string): Promise<RoadmapRunView>;
  /** Another person asks, for their own computers: core's `askRoadmapRun` as `who`. */
  askAs(who: Login, request: AskRoadmapRunRequest): Promise<AskRoadmapRunResponse>;
}

const fail = (code: DecisionsError["code"], message: string) => new DecisionsError({ code, message });

/** A made-up report that fits `input`: the first item of each epic done, the rest left. */
export function mockWhatsLeftReport(input: WhatsLeftInput): WhatsLeftReport {
  const done: WhatsLeftReport["done"] = [];
  const left: WhatsLeftReport["left"] = [];
  for (const epic of input.epics) {
    const github = epic.items.filter((item) => item.kind === "issue" || item.kind === "pullRequest");
    if (github[0]) done.push({ epic: epic.id, text: `The first piece of ${epic.title} is merged.`, refs: [github[0].ref] });
    for (const item of github.slice(1, 3)) {
      left.push({ epic: epic.id, text: `Finish ${item.ref}.`, next: item.kind === "pullRequest" ? "review" : "build", waitsOn: "", refs: [item.ref] });
    }
    for (const item of epic.inTheWay.slice(0, 2)) {
      left.push({
        epic: epic.id,
        text: item.title ? `Settle: ${item.title}` : `Settle ${item.ref}.`,
        next: item.kind === "decision" ? "decide" : item.kind === "question" ? "answer" : "other",
        waitsOn: "",
        refs: [item.ref],
      });
    }
  }
  return {
    summary: `Made up by the mock: ${done.length} done, ${left.length} left across ${input.epics.length} ${input.epics.length === 1 ? "epic" : "epics"}.`,
    done,
    left: left.slice(0, 100),
    notListed: [{ epic: "", text: "An open issue about the same work is in no epic.", refs: [`${input.repository}#7300`] }],
    commits: [{ repository: input.repository, sha: MOCK_SHA }],
  };
}

export function createMockRoadmapRuns(deps: MockRunsDeps): MockRunsApi {
  const { viewer, now, wait, guard } = deps;
  let runs: RoadmapRun[] = [];
  let number = 0;
  let seeding: Promise<void> | null = null;

  const changed = (id: string) => deps.emit({ subject: "roadmapRun", seq: deps.nextSeq(), at: new Date(now()).toISOString(), run: id });
  const find = (id: string): RoadmapRun => {
    const run = runs.find((held) => held.id === id);
    if (!run) throw fail("not_found", `There is no roadmap run ${id}.`);
    return run;
  };
  const put = (run: RoadmapRun) => {
    runs = runs.map((held) => (held.id === run.id ? run : held));
  };

  /** The made-up answer about PQAI, asked two days ago and answered on this Mac. */
  const seed = () => {
    seeding ??= (async () => {
      if (!deps.seeded) return;
      const world = await deps.world();
      const scope = { kind: "category", category: "pqai" } as const;
      let target;
      try {
        target = scopeTarget(world, scope);
      } catch {
        return;
      }
      const asked = now() - 2 * 86_400_000;
      let run = askRun(`run_${++number}`, "whatsLeft", scope, target.title, target.repo, viewer, asked);
      const input = buildInput(world, scope, target.repo, null);
      run = claimRun(run, viewer, MOCK_RUN_DEVICE, MOCK_RUN_COMPUTER, { kind: "whatsLeft", ...input }, asked + 60_000);
      const answer = acceptReport(run, MOCK_RUN_DEVICE, mockWhatsLeftReport(input), MOCK_RUN_MODEL);
      run = finishRun(run, MOCK_RUN_DEVICE, answer, "thr_mock_whats_left", MOCK_RUN_MODEL, asked + 13 * 60_000);
      runs = [...runs, run];
    })();
    return seeding;
  };

  const take = async (id: string): Promise<RoadmapRunView> => {
    const world = await deps.world();
    const run = giveUpIfExpired(find(id), now());
    const input = buildInput(world, run.scope, run.repo, lastAnswer(runs, run.kind, run.scope));
    const taken = claimRun(run, viewer, MOCK_RUN_DEVICE, MOCK_RUN_COMPUTER, { kind: "whatsLeft", ...input }, now());
    put(taken);
    changed(id);
    return runViewOf(taken, now());
  };

  /** The run, given up first when it waited or ran too long, as core's store does before anything is written. */
  const current = (id: string): RoadmapRun => {
    const held = find(id);
    const run = giveUpIfExpired(held, now());
    if (run !== held) {
      put(run);
      changed(id);
    }
    return run;
  };

  const answer = (id: string, report?: WhatsLeftReport): RoadmapRunView => {
    const run = current(id);
    if (!run.input) throw fail("invalid_transition", "This run is already over.");
    const { kind: _, ...input } = run.input;
    const kept = acceptReport(run, MOCK_RUN_DEVICE, report ?? mockWhatsLeftReport(input), MOCK_RUN_MODEL);
    const done = finishRun(run, MOCK_RUN_DEVICE, kept, `thr_mock_${id}`, MOCK_RUN_MODEL, now());
    put(done);
    changed(id);
    return runViewOf(done, now());
  };

  /** "This computer" picks the run up and answers it, as the runner would with both switches on. */
  const simulate = (id: string) => {
    const runner = deps.runner();
    if (!deps.simulateRunner || deps.mode !== "app" || !runner.enabled || !runner.answerWhatsLeft) return;
    setTimeout(() => {
      void take(id)
        .then(() => setTimeout(() => {
          try {
            answer(id);
          } catch {
            // Stopped meanwhile: nothing is handed in.
          }
        }, MOCK_ANSWER_MS))
        .catch(() => undefined);
    }, MOCK_TAKE_MS);
  };

  /** Core's `ask_roadmap_run` as `by`: their own open run of the scope, or a new one. */
  const ask = async (by: Login, request: AskRoadmapRunRequest): Promise<AskRoadmapRunResponse> => {
    await seed();
    const open = openRun(runs, request.kind, request.scope, by, now());
    if (open) return { run: runViewOf(open, now()), already: true };
    runs = runs.map((run) => (run.kind === request.kind ? giveUpIfExpired(run, now()) : run));
    const target = scopeTarget(await deps.world(), request.scope);
    const run = askRun(`run_${++number}`, request.kind, request.scope, target.title, target.repo, by, now());
    runs = [...runs, run];
    changed(run.id);
    if (sameLogin(by, viewer)) simulate(run.id);
    return { run: runViewOf(run, now()), already: false };
  };

  return {
    async askRoadmapRun(request) {
      await wait();
      guard();
      return ask(viewer, request);
    },
    askAs: ask,
    async roadmapRuns(query) {
      await wait();
      guard();
      await seed();
      return scopeRunsList(runs, query, viewer, now());
    },
    async roadmapRun(id) {
      await wait();
      guard();
      await seed();
      return runViewOf(find(id), now());
    },
    async stopRoadmapRun(id) {
      await wait();
      guard();
      const run = giveUpIfExpired(find(id), now());
      if (run !== find(id)) put(run);
      const stopped = stopRun(run, viewer, now());
      put(stopped);
      changed(id);
      return runViewOf(stopped, now());
    },
    takeRun: take,
    async answerRun(id, report) {
      return answer(id, report);
    },
    async failTheRun(id, error) {
      const failed = failRun(current(id), MOCK_RUN_DEVICE, error, null, now());
      put(failed);
      changed(id);
      return runViewOf(failed, now());
    },
  };
}
