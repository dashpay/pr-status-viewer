// The mock's copy of core's rules for runs of roadmap jobs ("What's
// left?"), held to the same cases as core's own tests
// (`crates/decisions-core/src/roadmap/runs/`) and to core's fixture: the
// run there is replayed through these rules and must come out as the file
// shows it.
import { describe, expect, it } from "vitest";
import fixture from "../../../crates/decisions-core/tests/fixtures/roadmap-run.json";
// Core's own files, so the limits and the words below cannot drift from them.
import coreLimits from "../../../crates/decisions-core/src/limits.rs?raw";
import coreRoadmap from "../../../crates/decisions-core/src/roadmap/mod.rs?raw";
import coreRuns from "../../../crates/decisions-core/src/roadmap/runs/mod.rs?raw";
import { DecisionsError } from "../api";
import type { Decision, Epic, EpicItem, GithubState, RoadmapRun, RoadmapSource, RunInput, WhatsLeftReport } from "../types";
import {
  GITHUB_STATE_WORDS,
  MAX_RUN_EPICS,
  MAX_RUN_ITEMS,
  MAX_RUN_PROBLEMS,
  MAX_WHATS_LEFT_LINES,
  MAX_WHATS_LEFT_LINE_CHARS,
  MAX_WHATS_LEFT_SUMMARY_CHARS,
  ROADMAP_RUN_LEASE_SECONDS,
  ROADMAP_RUN_WAIT_HOURS,
  RUN_HOLD_RAN_OUT,
  acceptReport,
  askRun,
  buildInput,
  claimRun,
  finishRun,
  giveUpIfExpired,
  isOpenAt,
  nobodyTookIt,
  openRun,
  readReport,
  scopeRunsList,
  scopeTarget,
  stateAt,
  stopRun,
  type RunWorld,
} from "./roadmapRunEngine";
import { applyEpicChanges, epicFromNew, joinItem, putCategory, seeItem } from "./roadmapEngine";

const dec = (day: number, minutes = 0) => Date.UTC(2026, 11, day, 12) + minutes * 60_000;
const HOUR = 3_600_000;
const REPO = "dashpay/platform";
const sam: RoadmapSource = { kind: "person", login: "sam" };
const pullRequest = (number: number): EpicItem => ({ kind: "pullRequest", repo: REPO, number });
const issue = (number: number): EpicItem => ({ kind: "issue", repo: REPO, number });

/** D-12, waiting for its decider: only what the rules read of a decision. */
const waiting = (number: number): Decision =>
  ({ id: `D-${number}`, question: `Which way should number ${number} go?`, status: { state: "needsYou" }, links: [] }) as unknown as Decision;

function placed(number: number, items: EpicItem[], at: number): Epic {
  let epic = epicFromNew({ title: "Segwit" }, `R-${number}`, sam, dec(17));
  epic = applyEpicChanges(
    epic,
    [
      { field: "title", value: `Epic ${number}` },
      { field: "category", value: "pqai" },
      { field: "project", value: REPO },
    ],
    sam,
    epic.version,
    at,
  ).epic;
  for (const item of items) epic = joinItem(epic, item, sam, epic.version, at).epic;
  return epic;
}

/** Core's `roadmap::testing::sighting`: closed at noon on the 19th when it is closed, seen at noon on `day`. */
const sighting = (title: string, state: GithubState, day: number) => ({
  title,
  state,
  closedAt: state === "open" ? null : new Date(dec(19)).toISOString(),
  observedAt: new Date(dec(day)).toISOString(),
});

/** Core's `Epic::see_item`, which must take the sight. */
function seen(epic: Epic, item: EpicItem, sight: ReturnType<typeof sighting>): Epic {
  const { epic: next, changed } = seeItem(epic, item, sight);
  expect(changed).toBe(true);
  return next;
}

/**
 * The world of core's fixture: the category PQAI with two open epics of
 * dashpay/platform. An app last saw pull request 7140 merged and issue 7100 open.
 */
function world(): RunWorld {
  return {
    categories: [putCategory(null, "pqai", "PQAI", null, sam, dec(18))],
    epics: [
      seen(
        placed(1, [pullRequest(7140), { kind: "decision", decision: "D-12" }], dec(18)),
        pullRequest(7140),
        sighting("Add the post-quantum key types", "merged", 19),
      ),
      seen(placed(2, [issue(7100)], dec(18)), issue(7100), sighting("Back up the new keys in the wallet", "open", 19)),
    ],
    decisions: [waiting(12)],
    questions: [],
    expectations: [],
  };
}

const report = (): WhatsLeftReport => ({
  summary: "The new key types are merged in Platform. What is left is the wallet side and one decision.",
  done: [{ epic: "R-1", text: "The post-quantum key types are merged.", refs: ["dashpay/platform#7140"] }],
  left: [
    { epic: "R-1", text: "Decide which key type the wallet offers first.", next: "decide", waitsOn: "sam", refs: ["D-12"] },
    { epic: "R-2", text: "Write the wallet's backup of the new keys.", next: "build", waitsOn: "", refs: ["dashpay/platform#7100"] },
  ],
  notListed: [{ epic: "", text: "Core has no RPC to read the new keys yet.", refs: ["dashpay/platform#7188"] }],
  commits: [{ repository: REPO, sha: "0123456789abcdef0123456789abcdef01234567" }],
});

function refusal(run: () => unknown): DecisionsError {
  try {
    run();
  } catch (e) {
    if (e instanceof DecisionsError) return e;
    throw e;
  }
  throw new Error("it was not refused");
}

/** A run about PQAI that Sam asked at noon on the 20th, taken a minute later. */
function taken(): RoadmapRun {
  const w = world();
  const scope = { kind: "category", category: "pqai" } as const;
  const { title, repo } = scopeTarget(w, scope);
  const run = askRun("run_1", "whatsLeft", scope, title, repo, "sam", dec(20));
  return claimRun(run, "sam", "dev_mac", "Sam's Mac Studio", { kind: "whatsLeft", ...buildInput(w, scope, repo, null) }, dec(20, 1));
}

describe("core's numbers and words", () => {
  it("should hold the limits core holds", () => {
    const limit = (name: string) =>
      Number(
        (coreLimits.match(new RegExp(`pub const ${name}: \\w+ = ([0-9_ *]+);`)) ?? [])[1]
          ?.replace(/_/g, "")
          .split("*")
          .reduce((a, b) => String(Number(a) * Number(b))),
      );
    expect(limit("ROADMAP_RUN_LEASE_SECONDS")).toBe(ROADMAP_RUN_LEASE_SECONDS);
    expect(limit("ROADMAP_RUN_WAIT_HOURS")).toBe(ROADMAP_RUN_WAIT_HOURS);
    expect(limit("MAX_RUN_EPICS")).toBe(MAX_RUN_EPICS);
    expect(limit("MAX_RUN_ITEMS")).toBe(MAX_RUN_ITEMS);
    expect(limit("MAX_RUN_PROBLEMS")).toBe(MAX_RUN_PROBLEMS);
    expect(limit("MAX_WHATS_LEFT_LINES")).toBe(MAX_WHATS_LEFT_LINES);
    expect(limit("MAX_WHATS_LEFT_LINE_CHARS")).toBe(MAX_WHATS_LEFT_LINE_CHARS);
    expect(limit("MAX_WHATS_LEFT_SUMMARY_CHARS")).toBe(MAX_WHATS_LEFT_SUMMARY_CHARS);
  });

  it("should word where an issue or a pull request stood as core does", () => {
    for (const [state, words] of Object.entries(GITHUB_STATE_WORDS)) {
      const variant = state.charAt(0).toUpperCase() + state.slice(1);
      expect(coreRoadmap).toContain(`GithubState::${variant} => "${words}",`);
    }
  });

  it("should word a run given up as core does", () => {
    expect(coreRuns).toContain(`"${RUN_HOLD_RAN_OUT}"`);
    expect(coreRuns).toContain("No computer of {run_by}'s took it within {ROADMAP_RUN_WAIT_HOURS} hours.");
    expect(nobodyTookIt("sam")).toMatch(/^No computer of sam's took it within 24 hours\./);
  });
});

describe("the rules", () => {
  it("should run a category in the repository most of its open epics are about", () => {
    const w = world();
    expect(scopeTarget(w, { kind: "category", category: "pqai" })).toEqual({ title: "PQAI", repo: REPO });
    expect(refusal(() => scopeTarget(w, { kind: "epic", epic: "R-9" })).code).toBe("not_found");
    expect(refusal(() => scopeTarget(w, { kind: "category", category: "gone" })).message).toBe("There is no category gone.");
  });

  it("should wait a day for a computer of the asker and give up a hold that ran out", () => {
    const w = world();
    const run = askRun("run_1", "whatsLeft", { kind: "epic", epic: "R-1" }, "Epic 1", REPO, "sam", dec(20));
    expect(isOpenAt(run, dec(20))).toBe(true);
    expect(refusal(() => claimRun(run, "ana", "d", "c", { kind: "whatsLeft", ...buildInput(w, run.scope, REPO, null) }, dec(20))).code).toBe("not_allowed");
    expect(stateAt(run, dec(21)).state).toEqual({ state: "failed", error: nobodyTookIt("sam") });
    const held = taken();
    expect(held.claim?.expiresAt).toBe("2026-12-20T15:01:00Z");
    expect(giveUpIfExpired(held, dec(20, 1) + 4 * HOUR).state).toEqual({ state: "failed", error: RUN_HOLD_RAN_OUT });
    expect(openRun([held], "whatsLeft", held.scope, "sam", dec(20, 5))).toBe(held);
  });

  it("should keep one open run per scope and asker, and show each person their own", () => {
    const scope = { kind: "epic", epic: "R-1" } as const;
    const sams = askRun("run_1", "whatsLeft", scope, "Epic 1", REPO, "sam", dec(20));
    const anas = askRun("run_2", "whatsLeft", scope, "Epic 1", REPO, "ana", dec(20, 1));
    const runs = [sams, anas];
    expect(openRun(runs, "whatsLeft", scope, "Sam", dec(20, 2))).toBe(sams);
    expect(openRun(runs, "whatsLeft", scope, "ana", dec(20, 2))).toBe(anas);
    expect(openRun(runs, "whatsLeft", scope, "kim", dec(20, 2))).toBeNull();
    const latest = (who: string) => scopeRunsList(runs, {}, who, dec(20, 2))[0].latest.id;
    expect(latest("sam")).toBe("run_1");
    expect(latest("ana")).toBe("run_2");
    expect(latest("kim")).toBe("run_2");
    expect(scopeRunsList(runs, { waiting: true }, "sam", dec(20, 2)).map((s) => s.latest.id)).toEqual(["run_1"]);
  });

  it("should let only the asker stop a run, and take nothing after", () => {
    const held = taken();
    expect(refusal(() => stopRun(held, "ana", dec(20, 2))).code).toBe("not_allowed");
    const stopped = stopRun(held, "Sam", dec(20, 2));
    expect(stopped.state).toEqual({ state: "stopped", by: "Sam" });
    expect(refusal(() => acceptReport(stopped, "dev_mac", report(), "m")).code).toBe("invalid_transition");
  });

  it("should refuse a report that names what it was not given", () => {
    const held = taken();
    const bad = report();
    bad.done.push({ epic: "R-9", text: "Done elsewhere.", refs: ["D-99"] });
    bad.left.push({ epic: "", text: "Ask.", next: "other", waitsOn: "not a login!", refs: ["evil/repo#1", "nonsense"] });
    bad.commits.push({ repository: "other/repo", sha: "xyz" });
    const fields = readReport(bad, held.input as Extract<RunInput, { kind: "whatsLeft" }>).problems.map((p) => p.field);
    expect(fields).toEqual([
      "done[1].epic",
      "done[1].refs[0]",
      "left[2].waitsOn",
      "left[2].refs[0]",
      "left[2].refs[1]",
      "commits[1].repository",
      "commits[1].sha",
    ]);
    expect(refusal(() => acceptReport(held, "dev_mac", bad, "m")).code).toBe("invalid_input");
  });

  it("should list the latest run of each scope with the last answer beside it", () => {
    const held = taken();
    const answered = finishRun(held, "dev_mac", acceptReport(held, "dev_mac", report(), "m"), "t", "m", dec(20, 13));
    const again = askRun("run_2", "whatsLeft", held.scope, "PQAI", REPO, "sam", dec(20, 30));
    const scopes = scopeRunsList([answered, again], {}, "sam", dec(20, 31));
    expect(scopes.map((s) => [s.latest.id, s.answer?.id ?? null])).toEqual([["run_2", "run_1"]]);
    expect(scopeRunsList([answered, again], { waiting: true }, "ana", dec(20, 31))).toEqual([]);
    expect(scopeRunsList([answered, again], { waiting: true }, "sam", dec(20, 31))).toHaveLength(1);
  });
});

describe("core's fixture", () => {
  it("should come out as core's fixture shows it when its run is replayed", () => {
    const held = taken();
    const answer = acceptReport(held, "dev_mac", report(), "claude-opus-5-5");
    const run = finishRun(held, "dev_mac", answer, "thr_whats_left", "claude-opus-5-5", dec(20, 13));
    // Core writes times without the milliseconds JavaScript adds.
    const written = JSON.parse(JSON.stringify(run).replace(/\.000Z/g, "Z"));
    expect(written).toEqual(fixture);
  });
});
