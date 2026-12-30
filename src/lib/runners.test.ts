import { describe, expect, it } from "vitest";
import type { Runner, RunnerJob, RunnerMachine, RunnerQueue } from "../types";
import { mockRunners } from "../mock/runners";
import {
  formatDuration,
  groupRunners,
  hasRunners,
  jobPlace,
  jobTime,
  machineText,
  machinesToShow,
  orgSummary,
  queueTypical,
  queueWaiting,
  runnersCount,
} from "./runners";

const NOW = Date.parse("2026-12-16T12:00:00Z");
const ago = (s: number) => new Date(NOW - s * 1000).toISOString();
const shown = (variant: Parameters<typeof mockRunners>[0]) => mockRunners(variant, NOW)!;

describe("the sidebar entry", () => {
  it("counts waiting jobs, else running ones", () => {
    const r = shown("unavailable");
    expect(runnersCount(r)).toBe("3 waiting");
    expect(runnersCount({ ...r, jobs: r.jobs.filter((j) => j.state === "running") })).toBe("5 running");
    expect(runnersCount(shown("empty"))).toBeNull();
    expect(runnersCount(null)).toBeNull();
  });

  it("is there for anything to see, and for a read that failed", () => {
    expect(hasRunners(shown("unavailable"))).toBe(true);
    expect(hasRunners({ ...shown("empty"), error: "GitHub could not be reached." })).toBe(true);
    expect(hasRunners(shown("empty"))).toBe(false);
    expect(hasRunners(null)).toBe(false);
  });
});

describe("the words", () => {
  const job: RunnerJob = shown("unavailable").jobs[0];
  const queue: RunnerQueue = shown("unavailable").queues[0];
  const machine: RunnerMachine = shown("unavailable").machines[0];

  it("formats durations", () => {
    expect([40, 750, 3900, 7200].map((s) => formatDuration(s * 1000))).toEqual(["40 s", "12 min", "1 h 5 min", "2 h"]);
  });

  it("says how long a job waits or runs, and calls out a wait over 10 minutes", () => {
    const waits = (queuedAt: string | null) => jobTime({ ...job, state: "queued", queuedAt }, NOW);
    expect(waits(ago(600))).toBe("Waiting 10 min");
    expect(waits(ago(661))).toBe("Waiting 11 min, long");
    expect(waits(null)).toBe("Waiting");
    expect(jobTime({ ...job, startedAt: ago(1200) }, NOW)).toBe("Running 20 min");
  });

  it("names the pull request, else the branch, else the repository", () => {
    expect(jobPlace({ ...job, prNumber: 7 })).toBe("dashpay/platform#7");
    expect(jobPlace({ ...job, prNumber: null, headBranch: "main" })).toBe("dashpay/platform · main");
    expect(jobPlace({ ...job, prNumber: null, headBranch: null })).toBe("dashpay/platform");
  });

  it("describes a queue", () => {
    expect(queueWaiting(queue, NOW)).toBe("2 waiting, longest 34 min");
    expect(queueWaiting({ ...queue, waiting: 0, oldestQueuedAt: null }, NOW)).toBe("Nothing waiting");
    expect(queueTypical(queue)).toBe("Waited 23 min, median of 14 jobs in the last hour");
    expect(queueTypical({ ...queue, typicalWaitJobs: 1 })).toBe("Waited 23 min, 1 job in the last hour");
    expect(queueTypical({ ...queue, typicalWaitSeconds: null })).toBe("No job started in the last hour");
  });

  it("never calls a machine without a job idle or offline", () => {
    expect(machineText({ ...machine, running: 1 }, NOW)).toBe("1 job running");
    expect(machineText({ ...machine, running: 4 }, NOW)).toBe("4 jobs running");
    expect(machineText({ ...machine, running: 0, lastSeenAt: ago(540) }, NOW)).toBe("Unknown now, last job seen 9 min ago");
  });
});

describe("registered runners", () => {
  it("take the place of the machines of the same owner only", () => {
    const listed = shown("listed");
    expect(machinesToShow(listed)).toEqual([]);
    const other = { ...listed.machines[0], owner: "someone" };
    expect(machinesToShow({ ...listed, machines: [...listed.machines, other] })).toEqual([other]);
    expect(machinesToShow(shown("failed"))).toHaveLength(7);
  });

  it("are grouped by the machine they share, busy first, the rest last", () => {
    const groups = groupRunners(shown("listed").orgs[0].runners);
    expect(groups.map((g) => [g.machine, g.runners.map((r) => r.name)])).toEqual([
      ["north-light", ["north-light-4f2a9c", "north-light-b71e03", "north-light-0d55e8"]],
      ["south-heavy", ["south-heavy-7b2c90", "south-heavy-e41d3a"]],
      [null, ["north-heavy-2c9d11", "orchard-mac-1", "gpu-box", "orchard-mac-2"]],
    ]);
    expect(groupRunners([])).toEqual([]);
  });

  it("are summed up in words", () => {
    const runners: Runner[] = shown("listed").orgs[0].runners;
    expect(orgSummary(runners)).toBe("5 busy, 2 idle, 2 offline");
    expect(orgSummary([])).toBe("No runners are registered");
  });
});
