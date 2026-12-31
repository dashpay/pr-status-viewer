import { describe, expect, it } from "vitest";
import coreDecision from "../../../crates/decisions-core/src/decision.rs?raw";
import coreOutcome from "../../../crates/decisions-core/src/outcome.rs?raw";
import coreGrading from "../../../crates/decisions-core/src/grading.rs?raw";
import { mockViews } from "../mock/mockApi";
import type { ActionView, DecisionView, EventKind, LogEntry } from "../types";
import { actionStatus, actionText, agreementText, answerText, canAskForGrading, closedByAgentSource, closedByAgentText, dueText, gradedOnText, gradedPick, gradingAskedBy, gradingAskedFor, isGradingCancelled, isLocal, isRestricted, movedByAgentSource, movedByAgentText, recordedByAgentSource, recordedByAgentText, SCORE_NAMES, SCORE_WEIGHT, scoreGroups, staleText, statusText, WAITING_FOR_SLOT } from "./text";

const byId = (id: string): DecisionView => mockViews().find((v) => v.decision.id === id)!;

describe("agreementText", () => {
  it("should say what the backend's pick agreement is, in words", () => {
    expect(agreementText(byId("D-14"))).toBe("Author agrees");
    expect(agreementText(byId("D-12"))).toBe("Author picks A");
    expect(agreementText(byId("D-23"))).toBe("No pick from the author");
    expect(agreementText(byId("D-17"))).toBe("Author picks A, not graded");
    expect(agreementText(byId("D-18"))).toBe("No pick, not graded");
  });

  it("should say the grading is out of date before anything else the view says", () => {
    const view = byId("D-16");
    expect(view.stale.length).toBeGreaterThan(0);
    expect(agreementText(view)).toBe("Grading out of date");
  });
});

describe("staleText", () => {
  it("should word every reason as core does", () => {
    expect(staleText({ reason: "readAtChanged" })).toBe("The decision now names other commits than the ones the grading read.");
    expect(staleText({ reason: "pullRequestMoved", repo: "dashpay/platform", number: 5, head: "abc1234" })).toBe(
      "Pull request dashpay/platform#5 has new commits since the grading.",
    );
    expect(staleText({ reason: "optionNotGraded", option: "C" })).toBe("Option C has no grade: it was added after the grading.");
    expect(staleText({ reason: "linkedDecisionAnswered", decision: "D-4" })).toBe("D-4, which this one must agree with, was answered after the grading.");
    expect(staleText({ reason: "optionGone", option: "D" })).toBe("The grading covers option D, which the decision no longer has.");
  });
});

describe("statusText", () => {
  it("should name the status, with what a deferral waits for and what replaced it", () => {
    expect(statusText({ state: "needsYou" })).toBe("Needs you");
    expect(statusText({ state: "notADecision" })).toBe("Not a decision");
    expect(statusText({ state: "deferred", until: { kind: "event", name: "the 5.2 release" }, returnTo: "needsYou" })).toBe(
      "Deferred until the 5.2 release",
    );
    expect(statusText({ state: "replaced", by: "D-7" })).toBe("Replaced by D-7");
  });
});

describe("a decision an agent closed", () => {
  const agent = { computer: "decide on Sam's Mac", thread: "thr_1", reason: "It shipped." };

  it("should be marked as ClosedByAgent::label does, and one a person closed not at all", () => {
    // Core's own words.
    expect(coreDecision).toContain('format!("Closed by an agent for {decider}")');
    expect(coreDecision).toContain('format!(" on {computer}")');
    expect(closedByAgentText({ decider: "sam", closedByAgent: agent })).toBe("Closed by an agent for sam");
    expect(closedByAgentText({ decider: "sam", closedByAgent: agent }, "SAM")).toBe("Closed by an agent for you");
    expect(closedByAgentText({ decider: "sam", closedByAgent: null })).toBeNull();
    expect(closedByAgentText({ decider: "sam" })).toBeNull();
  });

  it("should say where it was closed from, when that is known", () => {
    expect(closedByAgentSource(agent)).toBe(" on decide on Sam's Mac, in thread thr_1");
    expect(closedByAgentSource({ ...agent, thread: null })).toBe(" on decide on Sam's Mac");
    expect(closedByAgentSource({ ...agent, computer: null, thread: null })).toBe("");
  });
});

describe("an answer an agent recorded for its decider", () => {
  const agent = { computer: "decide on Sam's Mac", thread: "thr_1", personSaid: "L-3 B" };
  const outcome = { answer: { kind: "option" as const, option: "B" }, note: null, decidedBy: "sam", decidedAt: "2026-12-28T10:00:00Z" };

  it("should be marked as RecordedByAgent::label does, and one the decider recorded not at all", () => {
    // Core's own words.
    expect(coreOutcome).toContain('format!("Recorded by an agent for {decider}")');
    expect(coreOutcome).toContain('format!(" on {computer}")');
    const recorded = { decider: "sam", outcome: { ...outcome, recordedByAgent: agent } };
    expect(recordedByAgentText(recorded)).toBe("Recorded by an agent for sam");
    expect(recordedByAgentText(recorded, "SAM")).toBe("Recorded by an agent for you");
    expect(recordedByAgentText({ decider: "sam", outcome })).toBeNull();
    expect(recordedByAgentText({ decider: "sam", outcome: null })).toBeNull();
  });

  it("should say where it was recorded from, when that is known", () => {
    expect(recordedByAgentSource(agent)).toBe(" on decide on Sam's Mac, in thread thr_1");
    expect(recordedByAgentSource({ ...agent, computer: null, thread: null })).toBe("");
  });
});

describe("a decision an agent moved to the team", () => {
  const agent = { from: "L-3", computer: "decide on Sam's Mac", thread: "thr_1" };
  const filedBy = { login: "sam", thread: null };

  it("should be marked as MovedByAgent::label does, and one nobody's agent moved not at all", () => {
    // Core's own words.
    expect(coreDecision).toContain('format!("Moved here by an agent for {person}")');
    expect(movedByAgentText({ filedBy, movedByAgent: agent })).toBe("Moved here by an agent for sam");
    expect(movedByAgentText({ filedBy, movedByAgent: agent }, "SAM")).toBe("Moved here by an agent for you");
    expect(movedByAgentText({ filedBy, movedByAgent: null })).toBeNull();
    expect(movedByAgentText({ filedBy })).toBeNull();
  });

  it("should say what moved it, when that is known, and which one it was", () => {
    expect(movedByAgentSource(agent)).toBe(" on decide on Sam's Mac, in thread thr_1. It was L-3");
    expect(movedByAgentSource({ ...agent, computer: null, thread: null })).toBe(". It was L-3");
  });
});

describe("isLocal", () => {
  it("should treat an L- id or local visibility as only on this Mac", () => {
    expect(isLocal({ id: "L-3", visibility: "team" })).toBe(true);
    expect(isLocal({ id: "D-3", visibility: "local" })).toBe(true);
    expect(isLocal({ id: "D-3", visibility: "team" })).toBe(false);
  });
});

describe("isRestricted", () => {
  it("should know a restricted decision by its id or its visibility, and never take it for a local one", () => {
    expect(isRestricted({ id: "S-3", visibility: "team" })).toBe(true);
    expect(isRestricted({ id: "D-3", visibility: "restricted" })).toBe(true);
    expect(isRestricted({ id: "D-3", visibility: "team" })).toBe(false);
    expect(isRestricted({ id: "L-3", visibility: "local" })).toBe(false);
    expect(isLocal({ id: "S-3", visibility: "restricted" })).toBe(false);
  });
});

describe("actions in words", () => {
  const action = (state: ActionView["action"]["state"], queuedReason: string | null = null): ActionView => ({
    action: {
      id: "a1",
      decision: "D-1",
      kind: { kind: "comment", repo: "dashpay/platform", number: 9, body: "x" },
      runBy: "sam",
      state,
      attempts: 0,
      createdAt: "2026-12-16T10:00:00Z",
      updatedAt: "2026-12-16T10:00:00Z",
    },
    queuedReason,
  });

  it("should say where each action stands", () => {
    expect(actionStatus(action({ state: "awaitingConfirmation" })).text).toBe("Waiting for you to confirm");
    expect(actionStatus(action({ state: "planned" })).text).toBe("Waiting for a computer");
    expect(actionStatus(action({ state: "planned" }, "5 open pull requests.")).text).toBe(`${WAITING_FOR_SLOT}: 5 open pull requests.`);
    const claim = { device: "d", computer: "Sam's Mac Studio", claimedAt: "2026-12-16T10:00:00Z", expiresAt: "2026-12-16T10:10:00Z" };
    expect(actionStatus(action({ state: "claimed", claim })).text).toBe("Running on Sam's Mac Studio");
    expect(actionStatus(action({ state: "failed", error: "502.", at: "2026-12-16T10:00:00Z" }))).toEqual({ tone: "fail", text: "Failed: 502." });
    expect(actionStatus(action({ state: "done", result: { kind: "threadStarted", thread: "t9" }, at: "2026-12-16T10:00:00Z" }))).toMatchObject({
      tone: "done",
      mono: "t9",
    });
    expect(
      actionStatus(action({ state: "done", result: { kind: "commented", url: "https://github.com/x/y/pull/1#c" }, at: "2026-12-16T10:00:00Z" })),
    ).toMatchObject({ link: { url: "https://github.com/x/y/pull/1#c" } });
  });

  it("should say what each action does in plain words", () => {
    expect(actionText({ kind: "messageThread", thread: "t1", text: "x" })).toBe("Message the waiting T3 Code thread t1 with the answer");
    expect(actionText({ kind: "releaseDecision", target: "D-4" })).toBe("Release decision D-4, which waits on this one");
    expect(
      actionText({
        kind: "startThread",
        link: "3",
        brief: { title: "Rename", t3Project: "/src/p", baseBranch: "v5.2-dev", provider: "p", model: "m", effort: "high", prompt: "x" },
      }),
    ).toBe("Start a new thread “Rename” in /src/p, from v5.2-dev, with m at high effort");
  });
});

describe("small words", () => {
  it("should describe an answer by its option or its words", () => {
    const d = byId("D-12").decision;
    expect(answerText({ kind: "option", option: "B" }, d)).toBe("B, “Rename it now”");
    expect(answerText({ kind: "other", text: "  Ask in March. " }, d)).toBe("Ask in March.");
  });

  it("should say when a decision is due", () => {
    const now = Date.parse("2026-12-16T12:00:00Z");
    expect(dueText(null, now)).toBeNull();
    expect(dueText("2026-12-21T12:00:00Z", now)).toBe("Due in 5 d");
    expect(dueText("2026-12-16T13:00:00Z", now)).toBe("Due today");
    expect(dueText("2026-12-14T12:00:00Z", now)).toBe("Overdue by 2 d");
  });
});

describe("the option an answer that trusts the grading records", () => {
  const decision = (id: string) => mockViews().find((v) => v.decision.id === id)!.decision;

  it("should be the grader's pick, as the decision spells it", () => {
    const d12 = decision("D-12");
    expect(gradedPick(d12)?.id).toBe("B");
    // Option ids ignore case, as in core.
    const lower = { ...d12, grading: { ...d12.grading!, report: { ...d12.grading!.report, pick: { option: "b", reason: "x" } } } };
    expect(gradedPick(lower)?.id).toBe("B");
  });

  it("should be nothing without a grading, or when the pick is no longer an option", () => {
    expect(gradedPick(decision("D-17"))).toBeNull();
    const d12 = decision("D-12");
    expect(gradedPick({ ...d12, options: d12.options.filter((o) => o.id !== "B") })).toBeNull();
  });
});

describe("asking for a grading", () => {
  const entry = (kind: EventKind, login = "sam"): LogEntry => ({
    event: { id: kind, decision: "D-1", who: { login, thread: null }, at: "2026-12-20T00:00:00Z", kind, summary: kind, detail: null },
    question: "Which?",
    project: null,
    area: null,
  });

  it("should allow it while the decision waits for its answer and is not put aside", () => {
    expect(canAskForGrading({ state: "needsYou" })).toBe(true);
    expect(canAskForGrading({ state: "grading" })).toBe(true);
    expect(canAskForGrading({ state: "deferred", until: { kind: "event", name: "the release" }, returnTo: "needsYou" })).toBe(false);
    expect(canAskForGrading({ state: "decided" })).toBe(false);
  });

  it("should see a request that no grading has answered yet", () => {
    expect(gradingAskedFor(undefined)).toBe(false);
    expect(gradingAskedFor([entry("filed")])).toBe(false);
    expect(gradingAskedFor([entry("filed"), entry("gradingRequested"), entry("commented")])).toBe(true);
    expect(gradingAskedFor([entry("filed"), entry("gradingRequested"), entry("graded")])).toBe(false);
    expect(gradingAskedFor([entry("gradingRequested"), entry("graded"), entry("gradingRequested")])).toBe(true);
  });

  it("should say who asked for the grading that waits: the last to ask", () => {
    expect(gradingAskedBy(undefined)).toBeNull();
    expect(gradingAskedBy([entry("filed", "ana")])).toBeNull();
    expect(gradingAskedBy([entry("gradingRequested", "ana")])).toBe("ana");
    // Someone else asked after: the job is theirs now.
    expect(gradingAskedBy([entry("gradingRequested", "ana"), entry("gradingRequested", "sam")])).toBe("sam");
    expect(gradingAskedBy([entry("gradingRequested", "ana"), entry("graded", "ana")])).toBeNull();
  });

  it("should say no grading waits once the one asked for was cancelled, until someone asks again", () => {
    const cancelled = (login: string): LogEntry => {
      const line = entry("statusChanged", login);
      return { ...line, event: { ...line.event, detail: { gradingCancelled: true } } };
    };
    expect(isGradingCancelled(cancelled("ana").event)).toBe(true);
    expect(gradingAskedBy([entry("gradingRequested", "ana"), cancelled("sam")])).toBeNull();
    expect(gradingAskedFor([entry("gradingRequested", "ana"), cancelled("sam")])).toBe(false);
    expect(gradingAskedBy([entry("gradingRequested", "ana"), cancelled("ana"), entry("gradingRequested", "sam")])).toBe("sam");
    // Any other status change leaves the grading waiting, whatever its detail holds.
    expect(isGradingCancelled(entry("statusChanged").event)).toBe(false);
    expect(isGradingCancelled({ detail: { gradingCancelled: "yes" } })).toBe(false);
    expect(isGradingCancelled({ detail: "gradingCancelled" })).toBe(false);
    expect(gradingAskedBy([entry("gradingRequested", "ana"), entry("statusChanged", "sam")])).toBe("ana");
  });

  it("should say which computer a grading came from, and nothing for an older one", () => {
    expect(gradedOnText({ gradedBy: { login: "sam", computer: "Sam's Mac Studio" } })).toBe(" on Sam's Mac Studio (sam)");
    expect(gradedOnText({ gradedBy: { login: "sam", computer: null } })).toBe(", handed in by sam");
    expect(gradedOnText({ gradedBy: null })).toBe("");
    expect(gradedOnText({})).toBe("");
  });
});

describe("the scores", () => {
  it("should count each score as core's `Weight` does", () => {
    // Core's `Weight::get`, and which score has which weight in `Scores::weighted`.
    for (const [variant, weight] of [["Most", "most"], ["Less", "less"], ["Least", "least"]] as const) {
      expect(coreGrading).toContain(`Weight::${variant} => ${SCORE_WEIGHT[weight]},`);
    }
    const field = (key: string) => key.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);
    for (const { key, weight } of SCORE_NAMES) {
      const variant = weight[0].toUpperCase() + weight.slice(1);
      expect(coreGrading, key).toMatch(new RegExp(`\\(self\\.${field(key)}\\??, Weight::${variant}\\)`));
    }
    expect(SCORE_NAMES.map((n) => n.key)).toEqual(["fit", "longTerm", "safety", "rules", "undo", "effort", "speed"]);
  });

  it("should group the seven scores by how much each counts, the heaviest first", () => {
    const groups = scoreGroups({ fit: 9, longTerm: 8, safety: 8, undo: 7, effort: 6, speed: 5, rules: 4 });
    expect(groups.map((g) => [g.weight, g.scores.map((s) => `${s.key} ${s.value}`)])).toEqual([
      ["most", ["fit 9", "longTerm 8"]],
      ["less", ["safety 8", "rules 4"]],
      ["least", ["undo 7", "effort 6", "speed 5"]],
    ]);
  });

  it("should leave a grading from before the long term value as one group in its own order", () => {
    const groups = scoreGroups({ fit: 9, safety: 8, undo: 7, effort: 6, speed: 5, rules: 4 });
    expect(groups).toHaveLength(1);
    expect(groups[0].weight).toBeNull();
    expect(groups[0].scores.map((s) => s.key)).toEqual(["fit", "safety", "undo", "effort", "speed", "rules"]);
  });
});
