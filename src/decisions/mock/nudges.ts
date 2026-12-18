// The mock's copy of core's rules for a person's Slack nudge settings
// (`crates/decisions-core/src/nudge/mod.rs`: `NudgeSettings::new`,
// `NudgeChange::problems`, `NudgeSettings::apply`), and the two calls the
// settings screen makes. Only the mock may use it. Nothing here sends
// anything: the mock has no Slack, and its recent nudges are made up.

import { DecisionsError } from "../api";
import type { Login, NudgeChange, NudgeRecord, NudgeSettings, NudgeSettingsView, Problem, PutNudgeSettingsRequest } from "../types";
import { invalid } from "./expectationEngine";

/** Core's `MAX_TIME_ZONE_CHARS`. */
const MAX_TIME_ZONE_CHARS = 64;
/** Core's `SlackUserId` pattern. */
const SLACK_MEMBER_ID = /^[UW][A-Z0-9]{2,23}$/;

/** Core's `NudgeSettings::new`: no Slack account, off, UTC, quiet from 19:00 to 09:00 and at weekends. */
export function newNudgeSettings(login: Login): NudgeSettings {
  return {
    login,
    slackUser: null,
    on: false,
    timeZone: "UTC",
    quiet: { from: 19, to: 9, weekends: true },
    since: null,
    problem: null,
    version: 0,
    updatedAt: null,
  };
}

/** Core's `is_time_zone`: `UTC`, or parts such as `America/Argentina/Buenos_Aires`. */
export function isTimeZone(text: string): boolean {
  return (
    text.length > 0 &&
    [...text].length <= MAX_TIME_ZONE_CHARS &&
    text.split("/").every((part) => /^[A-Za-z][A-Za-z0-9_+-]*$/.test(part))
  );
}

/** Core's `NudgeChange::problems`, with its fields and words, in its order. */
export function nudgeChangeProblems(change: NudgeChange): Problem[] {
  const problems: Problem[] = [];
  if (!isTimeZone(change.timeZone.trim())) {
    problems.push({ field: "timeZone", message: "The time zone must be a name such as Europe/Berlin or UTC." });
  }
  if (change.quiet.from > 23) problems.push({ field: "quiet.from", message: "Quiet hours start at an hour from 0 to 23." });
  if (change.quiet.to > 23) problems.push({ field: "quiet.to", message: "Quiet hours end at an hour from 0 to 23." });
  if (change.on && change.slackUser == null) {
    problems.push({ field: "slackUser", message: "Give your Slack member ID to get nudges in Slack." });
  }
  return problems;
}

/**
 * Core's `NudgeSettings::apply`, with the refusal as the API says it.
 * Turning nudges on, or another account while they are on, starts them
 * afresh at `at`; a change clears the problem noted.
 */
export function applyNudgeChange(settings: NudgeSettings, change: NudgeChange, expectedVersion: number, at: string): NudgeSettings {
  if (expectedVersion !== settings.version) {
    throw new DecisionsError({
      code: "version_conflict",
      message: `The settings have changed since they were read: they are at version ${settings.version}, not ${expectedVersion}.`,
      currentVersion: settings.version,
    });
  }
  const problems = nudgeChangeProblems(change);
  if (problems.length) throw invalid(problems);
  const fresh = change.on && (!settings.on || change.slackUser !== settings.slackUser);
  return {
    ...settings,
    since: !change.on ? null : fresh ? at : (settings.since ?? at),
    slackUser: change.slackUser,
    on: change.on,
    timeZone: change.timeZone.trim(),
    quiet: { ...change.quiet },
    problem: null,
    version: settings.version + 1,
    updatedAt: at,
  };
}

export interface MockNudgesOptions {
  viewer: Login;
  /** The mock's clock. */
  now(): number;
  wait(): Promise<void>;
  /** Throws as the hub would when the team's service cannot be reached. */
  guard(): void;
  /** Whether the made-up service sends Slack messages. */
  delivery: boolean;
  /** Start with nudges on and a few sent, as in a browser; or as someone who never set any. */
  linked: boolean;
}

export interface MockNudges {
  nudgeSettings(): Promise<NudgeSettingsView>;
  putNudgeSettings(request: PutNudgeSettingsRequest): Promise<NudgeSettingsView>;
}

/** A made-up nudge, `hoursAgo` before now. */
function record(viewer: Login, now: number, hoursAgo: number, rest: Pick<NudgeRecord, "kind" | "about" | "state" | "reason">): NudgeRecord {
  const at = new Date(now - hoursAgo * 3_600_000).toISOString();
  const id = rest.about ? (rest.about.kind === "expectation" ? rest.about.expectation : rest.about.question) : "welcome";
  return {
    key: `${id}:${rest.kind}:${viewer.toLowerCase()}:${at}`,
    to: viewer,
    covers: [],
    claimedAt: at,
    finishedAt: at,
    attempts: 1,
    ...rest,
  };
}

export function createMockNudges(options: MockNudgesOptions): MockNudges {
  const { viewer, now, wait, guard, delivery } = options;
  let settings = newNudgeSettings(viewer);
  let recent: NudgeRecord[] = [];
  if (options.linked) {
    const since = new Date(now() - 72 * 3_600_000).toISOString();
    settings = applyNudgeChange(
      settings,
      { slackUser: "U012AB3CD", on: true, timeZone: "Europe/Berlin", quiet: { from: 19, to: 9, weekends: true } },
      0,
      since,
    );
    const t = now();
    recent = [
      record(viewer, t, 3, { kind: "arrived", about: { kind: "question", question: "Q-2" }, state: "sent", reason: null }),
      record(viewer, t, 26, { kind: "dueSoon", about: { kind: "expectation", expectation: "E-3" }, state: "sent", reason: null }),
      record(viewer, t, 50, { kind: "arrived", about: { kind: "expectation", expectation: "E-1" }, state: "unknown", reason: "Slack gave no clear answer to the post: timed out" }),
      record(viewer, t, 71, { kind: "welcome", about: null, state: "sent", reason: null }),
    ];
  }
  const view = (): NudgeSettingsView => ({ settings: { ...settings }, delivery, recent: [...recent] });
  return {
    async nudgeSettings() {
      await wait();
      guard();
      return view();
    },
    async putNudgeSettings(request) {
      await wait();
      guard();
      const { expectedVersion, ...change } = request;
      // The service cannot read a body whose member ID is not one.
      if (change.slackUser != null && !SLACK_MEMBER_ID.test(change.slackUser)) {
        throw new DecisionsError({ code: "invalid_input", message: "The request could not be read: that is not a Slack member ID." });
      }
      settings = applyNudgeChange(settings, change, expectedVersion, new Date(now()).toISOString());
      return view();
    },
  };
}
