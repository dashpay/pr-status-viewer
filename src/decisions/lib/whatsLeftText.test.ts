import { describe, expect, it } from "vitest";
// Core's own files, so the words below cannot drift from them.
import coreRuns from "../../../crates/decisions-core/src/roadmap/runs/mod.rs?raw";
import coreWhatsLeft from "../../../crates/decisions-core/src/roadmap/runs/whats_left.rs?raw";
import type { RoadmapRunView } from "../types";
import {
  NEXT_ACTION_LABEL,
  RUN_KIND_LABEL,
  RUN_STATE_LABEL,
  answeredLine,
  refLabel,
  refText,
  refUrl,
  runStatusLine,
  scopeWords,
} from "./whatsLeftText";

const camel = (name: string) => name.charAt(0).toLowerCase() + name.slice(1);

function labels(source: string, type: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of source.matchAll(new RegExp(`${type}::(\\w+) => "([^"]*)"`, "g"))) found[camel(m[1])] = m[2];
  return found;
}

const NOW = Date.parse("2026-12-20T14:00:00Z");

const run = (extra: Partial<RoadmapRunView> = {}): RoadmapRunView => ({
  id: "run_1",
  kind: "whatsLeft",
  scope: { kind: "epic", epic: "R-3" },
  title: "Post-quantum keys",
  repo: "dashpay/platform",
  askedBy: "sam",
  askedAt: "2026-12-20T12:00:00Z",
  runBy: "sam",
  state: { state: "asked" },
  computer: null,
  startedAt: null,
  leaseUntil: null,
  thread: null,
  model: null,
  endedAt: null,
  ...extra,
});

describe("core's words", () => {
  it("should name each state of a run exactly as RunStateKind::label does", () => {
    expect(labels(coreRuns, "RunStateKind")).toEqual(RUN_STATE_LABEL);
  });

  it("should name each next step exactly as NextAction::label does", () => {
    expect(labels(coreWhatsLeft, "NextAction")).toEqual(NEXT_ACTION_LABEL);
  });

  it("should name each kind of run exactly as RunKind::label does", () => {
    expect(labels(coreRuns, "RunKind")).toEqual(RUN_KIND_LABEL);
  });
});

describe("status lines", () => {
  it("should say whose computer a run waits for, and which runs it", () => {
    expect(runStatusLine(run(), NOW)).toBe("Waiting for sam's computer…");
    const running = runStatusLine(
      run({ state: { state: "running" }, computer: "Sam's Mac Studio", startedAt: "2026-12-20T12:01:00Z" }),
      NOW,
    );
    expect(running).toMatch(/^Running on Sam's Mac Studio since .+…$/);
    expect(runStatusLine(run({ state: { state: "failed", error: "The thread failed." } }), NOW)).toBe("The thread failed.");
    expect(runStatusLine(run({ state: { state: "stopped", by: "sam" } }), NOW)).toBe("Stopped by sam.");
  });

  it("should say who asked, when it answered, the computer and the commits", () => {
    const line = answeredLine(
      run({ endedAt: "2026-12-20T12:13:00Z", computer: "Sam's Mac Studio" }),
      [{ repo: "dashpay/platform", sha: "0123456789abcdef0123456789abcdef01234567" }],
      NOW,
    );
    expect(line).toMatch(/^Asked by sam · answered .+ · on Sam's Mac Studio · read at dashpay\/platform@0123456$/);
  });

  it("should name what a run is about", () => {
    expect(scopeWords({ kind: "epic", epic: "R-3" }, "Keys")).toBe("R-3");
    expect(scopeWords({ kind: "category", category: "pqai" }, "PQAI")).toBe("the category PQAI");
  });
});

describe("references", () => {
  it("should open an issue or a pull request on GitHub and the rest in the app", () => {
    expect(refUrl({ kind: "pullRequest", repo: "dashpay/platform", number: 7140 })).toBe("https://github.com/dashpay/platform/pull/7140");
    expect(refUrl({ kind: "issue", repo: "dashpay/platform", number: 7100 })).toBe("https://github.com/dashpay/platform/issues/7100");
    expect(refUrl({ kind: "github", repo: "dashpay/dash", number: 6500 })).toBe("https://github.com/dashpay/dash/issues/6500");
    expect(refUrl({ kind: "decision", decision: "D-12" })).toBeNull();
    expect(refText({ kind: "github", repo: "dashpay/dash", number: 6500 })).toBe("dashpay/dash#6500");
    expect(refText({ kind: "question", question: "Q-3" })).toBe("Q-3");
    expect(refLabel({ kind: "expectation", expectation: "E-7" })).toBe("Expectation E-7");
  });
});
