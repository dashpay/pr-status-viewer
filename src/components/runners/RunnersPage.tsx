// The Runners view: the self-hosted GitHub Actions runners the tracked
// projects use. How long each label's queue is, the jobs waiting and running,
// then the runners: an organization's registered ones when GitHub lists them
// for this sign-in, else the machines the jobs were seen on. Everything shows
// as the backend sent it. Opening the view asks for a read; so do its button,
// the header's sync, ⌘R and pull to refresh (store.refresh). Shown by Shell
// in place of the PR table.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { useApp } from "../../state/store";
import { useIsPhone } from "../../lib/layout";
import {
  RUNNER_STATUS_LABEL,
  SEEN_NOTE,
  UNAVAILABLE_NOTE,
  groupRunners,
  isLongWait,
  jobOnRunner,
  jobPlace,
  jobTime,
  machineText,
  machinesToShow,
  orgSummary,
  queueTypical,
  queueWaiting,
  runnerStatus,
} from "../../lib/runners";
import type { Runner, RunnerJob, RunnerMachine, RunnerOrg, RunnerQueue } from "../../types";
import { formatAgo, useNow } from "../shell/time";
import { PullToRefresh } from "../table/PullToRefresh";
import "./RunnersPage.css";

/** "Reading…" stands for at most this long: a read that is not due soon sends nothing. */
const READING_MAX_MS = 60_000;

export function RunnersPage() {
  const runners = useApp((s) => s.snapshot?.runners ?? null);
  const refreshRunners = useApp((s) => s.refreshRunners);
  const isPhone = useIsPhone();
  const scrollRef = useRef<HTMLDivElement>(null);
  const now = useNow(1000);

  useEffect(() => {
    void refreshRunners();
  }, [refreshRunners]);

  const machines = runners ? machinesToShow(runners) : [];
  const queued = runners?.jobs.filter((j) => j.state === "queued") ?? [];
  const running = runners?.jobs.filter((j) => j.state === "running") ?? [];
  const unlisted = runners?.orgs.some((o) => o.list === "unavailable") ?? false;

  return (
    <div className="runners">
      <div ref={scrollRef} className="runners__scroll">
        {isPhone && <PullToRefresh scroller={scrollRef} />}
        <ReadLine readAt={runners?.readAt ?? null} now={now} />
        {runners == null ? (
          <p className="runners__note dim" role="status">
            The runners show here after the first read.
          </p>
        ) : (
          <>
            {runners.error && (
              <p className="runners__note runners__error" role="status">
                <span aria-hidden="true">⚠ </span>
                {runners.error}
              </p>
            )}
            <Section title="Queues by label">
              {runners.queues.length === 0 ? (
                <p className="runners__note dim">No jobs for self-hosted runners now or in the last hour.</p>
              ) : (
                <ul className="runner-rows">
                  {runners.queues.map((q) => (
                    <QueueRow key={`${q.owner} ${q.labels.join(" ")}`} queue={q} now={now} />
                  ))}
                </ul>
              )}
              {runners.runsNotRead > 0 && (
                <p className="runners__note dim">
                  {runners.runsNotRead === 1 ? "1 workflow run was" : `${runners.runsNotRead} workflow runs were`} not read
                  yet, to spare GitHub's rate limit. The counts can be low.
                </p>
              )}
            </Section>
            {queued.length > 0 && <JobSection title="Waiting for a runner" jobs={queued} now={now} />}
            {running.length > 0 && <JobSection title="Running" jobs={running} now={now} />}
            {runners.orgs
              .filter((o) => o.list !== "unavailable")
              .map((org) => (
                <OrgSection key={org.login} org={org} jobs={running} />
              ))}
            {machines.length > 0 && (
              <Section title="Runners seen in jobs" aside={String(machines.length)}>
                <p className="runners__note dim">
                  {SEEN_NOTE}
                  {unlisted && ` ${UNAVAILABLE_NOTE}`}
                </p>
                <ul className="runner-rows">
                  {machines.map((m) => (
                    <MachineRow key={`${m.owner} ${m.name}`} machine={m} now={now} />
                  ))}
                </ul>
              </Section>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** "Read 12 s ago", a refresh button, and why the last refresh was refused. */
function ReadLine({ readAt, now }: { readAt: string | null; now: number }) {
  const error = useApp((s) => s.runnersError);
  const refreshRunners = useApp((s) => s.refreshRunners);
  // The read a press asked for has landed once `readAt` moved on.
  const [asked, setAsked] = useState<{ at: number; readAt: string | null } | null>(null);
  const reading = asked != null && !error && asked.readAt === readAt && now - asked.at < READING_MAX_MS;
  return (
    <div className="runners__read">
      <span className="runners__read-text dim">
        {reading && <span className="spinner" aria-hidden="true" />}
        {reading ? "Reading…" : readAt ? `Read ${formatAgo(readAt, now)}` : "Not read yet"}
      </span>
      <button
        type="button"
        className="btn ghost runners__refresh"
        aria-disabled={reading || undefined}
        onClick={() => {
          if (reading) return;
          setAsked({ at: Date.now(), readAt });
          void refreshRunners();
        }}
      >
        Refresh runners
      </button>
      {error && (
        <p className="runners__read-error" role="alert">
          <span aria-hidden="true">⚠ </span>
          Could not read the runners: {error}
        </p>
      )}
    </div>
  );
}

function Section({ title, aside, children }: { title: string; aside?: string; children: ReactNode }) {
  const id = `runners-${title.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`;
  return (
    <section aria-labelledby={id}>
      <h2 id={id} className="runners__head">
        <span className="runners__title">{title}</span>
        {aside && <span className="dim">{aside}</span>}
      </h2>
      {children}
    </section>
  );
}

function Labels({ labels }: { labels: string[] }) {
  return (
    <span className="runner-labels">
      {labels.map((l) => (
        <span key={l} className="runner-label">
          {l}
        </span>
      ))}
    </span>
  );
}

function QueueRow({ queue, now }: { queue: RunnerQueue; now: number }) {
  const long = isLongWait(queue.oldestQueuedAt, now);
  return (
    <li className={`runner-row${long ? " long" : ""}`}>
      <Labels labels={queue.labels} />
      <span className={long ? "runner-row__long" : queue.waiting ? undefined : "dim"}>
        {long && <span aria-hidden="true">⚠ </span>}
        {queueWaiting(queue, now)}
      </span>
      <span className={queue.running ? undefined : "dim"}>{queue.running} running</span>
      <span className="dim">{queueTypical(queue)}</span>
    </li>
  );
}

function MachineRow({ machine, now }: { machine: RunnerMachine; now: number }) {
  return (
    <li className="runner-row machine">
      <span className="mono runner-row__name">{machine.name}</span>
      <span className={machine.running ? "runner-row__busy" : "dim"}>{machineText(machine, now)}</span>
      <Labels labels={machine.labels} />
    </li>
  );
}

function JobSection({ title, jobs, now }: { title: string; jobs: RunnerJob[]; now: number }) {
  const openUrl = useApp((s) => s.openUrl);
  return (
    <Section title={title} aside={String(jobs.length)}>
      <ul className="runner-rows">
        {jobs.map((job) => {
          const long = job.state === "queued" && isLongWait(job.queuedAt, now);
          return (
            <li key={job.jobId}>
              <button
                type="button"
                className={`runner-row job${long ? " long" : ""}`}
                title="Open the job on GitHub"
                onClick={() => void openUrl(job.url).catch(() => undefined)}
              >
                <span className="runner-row__name">
                  {job.name} <span className="dim">{job.workflow}</span>
                </span>
                <span className="dim runner-row__name">{jobPlace(job)}</span>
                {job.runnerName ? (
                  <span className="runner-row__name dim">
                    on <span className="mono">{job.runnerName}</span>
                  </span>
                ) : (
                  <Labels labels={job.labels} />
                )}
                <span className={long ? "runner-row__long" : "dim"}>
                  {long && <span aria-hidden="true">⚠ </span>}
                  {jobTime(job, now)}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </Section>
  );
}

function OrgSection({ org, jobs }: { org: RunnerOrg; jobs: RunnerJob[] }) {
  const title = `Registered runners of ${org.login}`;
  if (org.list !== "listed") {
    return (
      <Section title={title}>
        <p className="runners__note dim">{org.message ?? "The list could not be read this time."}</p>
      </Section>
    );
  }
  const groups = groupRunners(org.runners);
  return (
    <Section title={title} aside={orgSummary(org.runners)}>
      {groups.map((g) => (
        <div key={g.machine ?? ""}>
          {groups.length > 1 && (
            <h3 className="runners__machine">
              <span className={g.machine ? "mono" : undefined}>{g.machine ?? "Other runners"}</span>{" "}
              <span className="dim">{g.runners.length}</span>
            </h3>
          )}
          <ul className="runner-rows">
            {g.runners.map((r) => (
              <RunnerRow key={r.id} runner={r} job={jobOnRunner(r, jobs)} />
            ))}
          </ul>
        </div>
      ))}
    </Section>
  );
}

function RunnerRow({ runner, job }: { runner: Runner; job: RunnerJob | null }) {
  const status = runnerStatus(runner);
  return (
    <li className="runner-row registered">
      <span className={`runner-row__status ${status}`}>
        <span className="runner-row__dot" aria-hidden="true" />
        {RUNNER_STATUS_LABEL[status]}
      </span>
      <span className="mono runner-row__name">{runner.name}</span>
      <span className="dim runner-row__name">{job ? `${job.name} · ${jobPlace(job)}` : ""}</span>
      <Labels labels={runner.labels} />
    </li>
  );
}
