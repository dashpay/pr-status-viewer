// Pure helpers for the Runners view: the sidebar's count, how long a job has
// waited or run, what each label's queue and each machine shows, and an
// organization's registered runners by machine. The backend counts and
// orders; nothing here does that again.

import type { Runner, RunnerJob, RunnerMachine, RunnerQueue, Runners } from "../types";

/** A queued job waiting longer than this is called out as a long wait. */
export const LONG_WAIT_MS = 10 * 60 * 1000;

/** What jobs can and cannot say, above the machines they were seen on. */
export const SEEN_NOTE =
  "Taken from workflow jobs of your projects in the last 24 hours. A runner that had no such job is not here, and one with no job now is unknown, not offline.";

/** Why an organization's registered runners are not listed: a normal state, with nothing to do about it. */
export const UNAVAILABLE_NOTE = "GitHub does not list the registered runners for your sign-in, so this is what jobs show.";

/** Whether there is anything to open the view for. */
export function hasRunners(runners: Runners | null | undefined): runners is Runners {
  if (!runners) return false;
  return (
    runners.queues.length > 0 ||
    runners.machines.length > 0 ||
    runners.error != null ||
    runners.orgs.some((o) => o.runners.length > 0)
  );
}

/** The short count beside "Runners": "3 waiting", else "6 running", else null. */
export function runnersCount(runners: Runners | null | undefined): string | null {
  const count = (state: RunnerJob["state"]) => runners?.jobs.filter((j) => j.state === state).length ?? 0;
  if (count("queued") > 0) return `${count("queued")} waiting`;
  return count("running") > 0 ? `${count("running")} running` : null;
}

/** Milliseconds since `iso`, never negative; null when unknown. */
export function elapsedMs(iso: string | null, now: number): number | null {
  const t = iso ? Date.parse(iso) : Number.NaN;
  return Number.isNaN(t) ? null : Math.max(0, now - t);
}

/** "40 s", "12 min", "1 h 5 min", "2 h". */
export function formatDuration(ms: number): string {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s} s`;
  const min = Math.floor(s / 60);
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  const rest = min % 60;
  return rest === 0 ? `${h} h` : `${h} h ${rest} min`;
}

export function isLongWait(since: string | null, now: number): boolean {
  const ms = elapsedMs(since, now);
  return ms != null && ms > LONG_WAIT_MS;
}

/** "Waiting 12 min, long", or "Running 5 min". */
export function jobTime(job: RunnerJob, now: number): string {
  const queued = job.state === "queued";
  const ms = elapsedMs(queued ? job.queuedAt : job.startedAt, now);
  const word = queued ? "Waiting" : "Running";
  if (ms == null) return word;
  return `${word} ${formatDuration(ms)}${queued && isLongWait(job.queuedAt, now) ? ", long" : ""}`;
}

/** Where the job comes from: "owner/name#123", or the repo and branch, or the repo alone. */
export function jobPlace(job: RunnerJob): string {
  if (job.prNumber != null) return `${job.repo}#${job.prNumber}`;
  return job.headBranch ? `${job.repo} · ${job.headBranch}` : job.repo;
}

/** "5 waiting, longest 22 min", or "Nothing waiting". */
export function queueWaiting(queue: RunnerQueue, now: number): string {
  if (queue.waiting === 0) return "Nothing waiting";
  const ms = elapsedMs(queue.oldestQueuedAt, now);
  return `${queue.waiting} waiting${ms == null ? "" : `, longest ${formatDuration(ms)}`}`;
}

/** "Waited 23 min, median of 38 jobs", for the jobs that started in the last hour. */
export function queueTypical(queue: RunnerQueue): string {
  if (queue.typicalWaitSeconds == null) return "No job started in the last hour";
  const jobs = queue.typicalWaitJobs === 1 ? "1 job" : `median of ${queue.typicalWaitJobs} jobs`;
  return `Waited ${formatDuration(queue.typicalWaitSeconds * 1000)}, ${jobs} in the last hour`;
}

/** "3 jobs running", or "Unknown now, last job seen 12 min ago". */
export function machineText(machine: RunnerMachine, now: number): string {
  if (machine.running > 0) return machine.running === 1 ? "1 job running" : `${machine.running} jobs running`;
  const ms = elapsedMs(machine.lastSeenAt, now);
  return `Unknown now${ms == null ? "" : `, last job seen ${formatDuration(ms)} ago`}`;
}

/** The machines of owners whose registered runners are not listed: a full list says more. */
export function machinesToShow(runners: Runners): RunnerMachine[] {
  const listed = new Set(runners.orgs.filter((o) => o.list === "listed").map((o) => o.login.toLowerCase()));
  return runners.machines.filter((m) => !listed.has(m.owner.toLowerCase()));
}

export type RunnerStatus = "busy" | "idle" | "offline";

export function runnerStatus(runner: Runner): RunnerStatus {
  if (!runner.online) return "offline";
  return runner.busy ? "busy" : "idle";
}

export const RUNNER_STATUS_LABEL: Record<RunnerStatus, string> = { busy: "Busy", idle: "Idle", offline: "Offline" };

const STATUS_ORDER: Record<RunnerStatus, number> = { busy: 0, idle: 1, offline: 2 };

/** The running job on `runner`, if the job list names it. */
export function jobOnRunner(runner: Runner, jobs: RunnerJob[]): RunnerJob | null {
  return jobs.find((j) => j.state === "running" && j.runnerName === runner.name) ?? null;
}

export interface RunnerGroup {
  /** The machine two or more runners share; null for the rest, which come last. */
  machine: string | null;
  runners: Runner[];
}

/** Registered runners by machine. Within a group: busy, idle, offline, then by name. */
export function groupRunners(runners: Runner[]): RunnerGroup[] {
  const byMachine = new Map<string, Runner[]>();
  const sorted = [...runners].sort(
    (a, b) => STATUS_ORDER[runnerStatus(a)] - STATUS_ORDER[runnerStatus(b)] || a.name.localeCompare(b.name),
  );
  for (const r of sorted) byMachine.set(r.machine, [...(byMachine.get(r.machine) ?? []), r]);
  const groups: RunnerGroup[] = [...byMachine]
    .filter(([, rs]) => rs.length > 1)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([machine, rs]) => ({ machine, runners: rs }));
  const rest = sorted.filter((r) => byMachine.get(r.machine)?.length === 1);
  return rest.length ? [...groups, { machine: null, runners: rest }] : groups;
}

/** "9 busy, 5 idle, 2 offline". Parts that are zero are left out. */
export function orgSummary(runners: Runner[]): string {
  const parts = (["busy", "idle", "offline"] as const)
    .map((status) => ({ status, n: runners.filter((r) => runnerStatus(r) === status).length }))
    .filter(({ n }) => n > 0)
    .map(({ status, n }) => `${n} ${status}`);
  return parts.length ? parts.join(", ") : "No runners are registered";
}
