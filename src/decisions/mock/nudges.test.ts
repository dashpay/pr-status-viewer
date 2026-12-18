// The mock's copy of core's rules for nudge settings, held to the same
// cases as core's own tests (`crates/decisions-core/src/nudge/mod.rs`) and
// to core's fixture: the settings there are made again through these rules
// and must come out as the file shows them.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/nudge-settings.json";
import { DecisionsError } from "../api";
import type { NudgeChange } from "../types";
import { applyNudgeChange, createMockNudges, isTimeZone, newNudgeSettings, nudgeChangeProblems } from "./nudges";

const change = (rest: Partial<NudgeChange> = {}): NudgeChange => ({
  slackUser: "U012AB3CD",
  on: true,
  timeZone: "UTC",
  quiet: { from: 19, to: 9, weekends: true },
  ...rest,
});

const refusal = (fn: () => unknown): DecisionsError => {
  try {
    fn();
  } catch (e) {
    return e as DecisionsError;
  }
  throw new Error("it was not refused");
};

describe("the mock's nudge settings", () => {
  it("should make core's fixture again", () => {
    const made = applyNudgeChange(
      newNudgeSettings("bruno"),
      change({ timeZone: "Europe/Berlin", quiet: { from: 20, to: 8, weekends: true } }),
      0,
      "2026-12-16T09:00:00Z",
    );
    expect(made).toEqual(fixture.settings);
  });

  it("should start afresh when nudges are turned on or another account is linked", () => {
    let settings = applyNudgeChange(newNudgeSettings("bruno"), change(), 0, "2026-12-14T10:00:00Z");
    expect(settings.since).toBe("2026-12-14T10:00:00Z");
    // Changing only the hours keeps the start.
    settings = applyNudgeChange(settings, change({ timeZone: " Europe/Berlin ", quiet: { from: 20, to: 8, weekends: false } }), 1, "2026-12-15T10:00:00Z");
    expect(settings.since).toBe("2026-12-14T10:00:00Z");
    expect(settings.timeZone).toBe("Europe/Berlin");
    expect(settings.version).toBe(2);
    // Another account starts again.
    settings = applyNudgeChange(settings, change({ slackUser: "U099ZZ" }), 2, "2026-12-15T10:00:00Z");
    expect(settings.since).toBe("2026-12-15T10:00:00Z");
    // Off forgets the start.
    settings = applyNudgeChange(settings, change({ slackUser: "U099ZZ", on: false }), 3, "2026-12-15T11:00:00Z");
    expect(settings.since).toBeNull();
  });

  it("should refuse a stale change and one that is not usable, with core's fields in core's order", () => {
    const settings = applyNudgeChange(newNudgeSettings("bruno"), change(), 0, "2026-12-14T10:00:00Z");
    const bad = change({ slackUser: null, timeZone: "Mars/Olympus Mons", quiet: { from: 24, to: 25, weekends: true } });
    const stale = refusal(() => applyNudgeChange(settings, bad, 0, "2026-12-14T10:00:00Z"));
    expect(stale.code).toBe("version_conflict");
    expect(stale.currentVersion).toBe(1);
    const invalid = refusal(() => applyNudgeChange(settings, bad, 1, "2026-12-14T10:00:00Z"));
    expect(invalid.code).toBe("invalid_input");
    expect(invalid.problems.map((p) => p.field)).toEqual(["timeZone", "quiet.from", "quiet.to", "slackUser"]);
    expect(nudgeChangeProblems(change())).toEqual([]);
  });

  it("should read only IANA names as time zones, as core does", () => {
    for (const good of ["UTC", "Europe/Berlin", "America/Argentina/Buenos_Aires", "Etc/GMT+3", "America/Port-au-Prince"]) {
      expect(isTimeZone(good), good).toBe(true);
    }
    for (const bad of ["", "/Europe", "Europe/", "Europe//Berlin", "+02:00", "Europe/Berlin Mitte", "../etc"]) {
      expect(isTimeZone(bad), bad).toBe(false);
    }
  });

  it("should answer the two calls as the service would, and refuse what it could not read", async () => {
    const nudges = createMockNudges({
      viewer: "sam",
      now: () => Date.parse("2026-12-16T09:00:00Z"),
      wait: async () => undefined,
      guard: () => undefined,
      delivery: false,
      linked: false,
    });
    const first = await nudges.nudgeSettings();
    expect(first.settings).toEqual(newNudgeSettings("sam"));
    expect(first.delivery).toBe(false);
    expect(first.recent).toEqual([]);
    const put = await nudges.putNudgeSettings({ expectedVersion: 0, ...change() });
    expect(put.settings.version).toBe(1);
    expect(put.settings.since).toBe("2026-12-16T09:00:00.000Z");
    await expect(nudges.putNudgeSettings({ expectedVersion: 1, ...change({ slackUser: "@sam" }) })).rejects.toMatchObject({ code: "invalid_input" });
  });
});
