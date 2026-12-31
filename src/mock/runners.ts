// Made-up self-hosted runners and jobs for the Runners view in a browser and
// in tests. Hosts, labels and job names are invented. Times are relative to
// "now" so waits stay believable. The queues and machines are written out, not
// counted: counting them is the backend's (github/runners/book.rs).

import type { Runner, RunnerJob, RunnerOrg, Runners } from "../types";

/** What `?runners=` (or `MockApiOptions.runners`) can ask for. */
export type MockRunnersVariant = "unavailable" | "listed" | "failed" | "error" | "empty" | "none";

const VARIANTS: MockRunnersVariant[] = ["unavailable", "listed", "failed", "error", "empty", "none"];

/** Reads `?runners=`; anything unknown is what most people see: no registered list. */
export function runnersVariant(raw: string | undefined): MockRunnersVariant {
  return VARIANTS.find((v) => v === raw) ?? "unavailable";
}

const ORG = "dashpay";
export const MOCK_RUNNERS_FAILED = "GitHub had a problem answering (HTTP 502).";
export const MOCK_RUNNERS_ERROR = "Could not read the jobs of dashpay/platform. GitHub could not be reached.";

const LIGHT = ["orchard-light"];
const HEAVY = ["orchard-heavy"];
const MAC = ["self-hosted", "macOS", "ARM64"];
const GPU = ["self-hosted", "Linux", "gpu"];

/** The snapshot's `runners` for one variant; null for "none". */
export function mockRunners(variant: MockRunnersVariant = "unavailable", now: number = Date.now()): Runners | null {
  if (variant === "none") return null;
  const ago = (seconds: number) => new Date(now - seconds * 1000).toISOString();
  const org: RunnerOrg = {
    login: ORG,
    list: variant === "listed" || variant === "failed" ? variant : "unavailable",
    message: variant === "failed" ? MOCK_RUNNERS_FAILED : null,
    runners: variant === "listed" ? registered() : [],
  };
  const base: Runners = { readAt: ago(42), jobs: [], queues: [], machines: [], orgs: [org], runsNotRead: 0, error: null };
  if (variant === "empty") return base;

  let id = 88_200_000;
  const job = (
    name: string,
    workflow: string,
    place: number | string,
    labels: string[],
    queued: number,
    runner?: [name: string, started: number],
  ): RunnerJob => ({
    repo: "dashpay/platform",
    jobId: ++id,
    name,
    workflow,
    state: runner ? "running" : "queued",
    labels,
    runnerName: runner?.[0] ?? null,
    queuedAt: ago(queued),
    startedAt: runner ? ago(runner[1]) : null,
    url: `https://github.com/dashpay/platform/actions/runs/1402/job/${id}`,
    headBranch: typeof place === "string" ? place : `feat/mock-${place}`,
    prNumber: typeof place === "number" ? place : null,
  });
  const queue = (labels: string[], waiting: number, oldest: number | null, running: number, wait: number | null, of: number) => ({
    owner: ORG,
    labels,
    waiting,
    oldestQueuedAt: oldest == null ? null : ago(oldest),
    running,
    typicalWaitSeconds: wait,
    typicalWaitJobs: of,
  });
  const machine = (name: string, labels: string[], running: number, seen: number) => ({
    owner: ORG,
    name,
    labels,
    running,
    lastSeenAt: ago(seen),
  });
  return {
    ...base,
    jobs: [
      job("Unit tests (ledger)", "Checks", 6038, LIGHT, 1500, ["north-light-4f2a9c", 1440]),
      job("Build wasm bundle", "Checks", 6038, HEAVY, 2400, ["north-heavy-2c9d11", 1020]),
      job("Simulator build", "Mobile", "v3.1-dev", MAC, 1080, ["orchard-mac-1", 780]),
      job("Integration suite (shard 2)", "Nightly", "v3.1-dev", HEAVY, 1900, ["south-heavy-7b2c90", 610]),
      job("Lint workspace", "Checks", 6022, LIGHT, 260, ["north-light-b71e03", 210]),
      job("Docker image (gateway)", "Release preview", "release/3.1", HEAVY, 2050),
      job("Integration suite (shard 3)", "Nightly", "v3.1-dev", HEAVY, 700),
      job("Simulator tests", "Mobile", 6034, MAC, 400),
    ],
    queues: [
      queue(HEAVY, 2, 2050, 2, 1390, 14),
      queue(MAC, 1, 400, 1, 300, 3),
      queue(LIGHT, 0, null, 2, 45, 31),
      queue(GPU, 0, null, 0, 2, 1),
    ],
    machines: [
      machine("north-heavy", HEAVY, 1, 42),
      machine("north-light", LIGHT, 2, 42),
      machine("orchard-mac-1", MAC, 1, 42),
      machine("south-heavy", HEAVY, 1, 42),
      machine("south-light", LIGHT, 0, 540),
      machine("gpu-box", GPU, 0, 2700),
      machine("orchard-mac-2", MAC, 0, 30_600),
    ],
    runsNotRead: 3,
    error: variant === "error" ? MOCK_RUNNERS_ERROR : null,
  };
}

function registered(): Runner[] {
  let id = 4100;
  const runner = (name: string, machine: string, os: string, labels: string[], state: "busy" | "idle" | "offline"): Runner => ({
    id: ++id,
    name,
    machine,
    os,
    online: state !== "offline",
    busy: state === "busy",
    labels,
  });
  return [
    runner("gpu-box", "gpu-box", "Linux", GPU, "offline"),
    runner("north-heavy-2c9d11", "north-heavy", "Linux", HEAVY, "busy"),
    runner("north-light-0d55e8", "north-light", "Linux", LIGHT, "idle"),
    runner("north-light-4f2a9c", "north-light", "Linux", LIGHT, "busy"),
    runner("north-light-b71e03", "north-light", "Linux", LIGHT, "busy"),
    runner("orchard-mac-1", "orchard-mac-1", "macOS", MAC, "busy"),
    runner("orchard-mac-2", "orchard-mac-2", "macOS", MAC, "offline"),
    runner("south-heavy-7b2c90", "south-heavy", "Linux", HEAVY, "busy"),
    runner("south-heavy-e41d3a", "south-heavy", "Linux", HEAVY, "idle"),
  ];
}
