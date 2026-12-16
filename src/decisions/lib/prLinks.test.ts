import { describe, expect, it } from "vitest";
import { mockSnapshot } from "../../mock/snapshot";
import { mockViews } from "../mock/mockApi";
import { matchesView, prsForView, viewCounts } from "../../lib/select";
import { rowNextStepWithCue } from "../../lib/selfReview";
import type { DecisionView } from "../types";
import {
  applyPrDecisions,
  DECIDE_STEP,
  DECISION_STAGE,
  marksFor,
  NO_PR_DECISIONS,
  prDecisionIndex,
  prKey,
  tagLabel,
  tagTitle,
} from "./prLinks";

const VIEWER = "QuantumExplorer";

/** A copy of a view with its status and decider changed, as the backend might send it. */
function as(view: DecisionView, patch: Partial<DecisionView["decision"]>): DecisionView {
  return { ...view, decision: { ...view.decision, ...patch } };
}

describe("prDecisionIndex", () => {
  it("should be the empty index when there are no decisions", () => {
    expect(prDecisionIndex([], VIEWER)).toBe(NO_PR_DECISIONS);
  });

  it("should list every open decision that blocks a pull request, in the order given", () => {
    const views = mockViews();
    const index = prDecisionIndex(views, VIEWER);
    // D-12 blocks dashpay/platform#6022 and is the viewer's to take now.
    expect(marksFor(index, { repo: "dashpay/platform", number: 6022 })).toEqual([
      { id: "D-12", question: "Should the SDK's fetch call be renamed before 5.2?", level: "high", mine: true },
    ]);
    // D-22 blocks #5750 but its decider is someone else.
    expect(marksFor(index, { repo: "dashpay/platform", number: 5750 })[0]).toMatchObject({ id: "D-22", mine: false });
    // Repositories compare without regard to case.
    expect(marksFor(index, { repo: "DashPay/Platform", number: 6022 })).toHaveLength(1);
    expect(marksFor(index, { repo: "dashpay/platform", number: 1 })).toEqual([]);
  });

  it("should leave out decisions that are not open, links that wait on a pull request, and other kinds of link", () => {
    const [view] = mockViews().filter((v) => v.decision.id === "D-12");
    const answered = as(view, { status: { state: "decided" } });
    expect(prDecisionIndex([answered], VIEWER)).toBe(NO_PR_DECISIONS);
    const waits = as(view, { links: view.decision.links.map((l) => ({ ...l, direction: "blockedBy" as const })) });
    expect(prDecisionIndex([waits], VIEWER)).toBe(NO_PR_DECISIONS);
  });

  it("should call a decision the viewer's only while it waits for them", () => {
    const [view] = mockViews().filter((v) => v.decision.id === "D-12");
    const grading = as(view, { status: { state: "grading" } });
    expect(marksFor(prDecisionIndex([grading], VIEWER), { repo: "dashpay/platform", number: 6022 })[0].mine).toBe(false);
    expect(marksFor(prDecisionIndex([view], "someone-else"), { repo: "dashpay/platform", number: 6022 })[0].mine).toBe(false);
    expect(marksFor(prDecisionIndex([view], "quantumexplorer"), { repo: "dashpay/platform", number: 6022 })[0].mine).toBe(true);
  });

  it("should change its key only when what it shows changes", () => {
    const views = mockViews();
    expect(prDecisionIndex(views, VIEWER).key).toBe(prDecisionIndex(mockViews(), VIEWER).key);
    expect(prDecisionIndex(views, VIEWER).key).not.toBe(prDecisionIndex(views, "someone-else").key);
  });
});

describe("applyPrDecisions", () => {
  it("should hand back the same snapshot without decisions", () => {
    const snapshot = mockSnapshot();
    expect(applyPrDecisions(snapshot, NO_PR_DECISIONS)).toBe(snapshot);
    expect(applyPrDecisions(snapshot, prDecisionIndex([], VIEWER))).toBe(snapshot);
  });

  it("should put a pull request that waits on the viewer's decision under Needs me, with the next step to decide", () => {
    const snapshot = mockSnapshot();
    const before = prsForView(snapshot, { kind: "needsMe" }).map((p) => p.id);
    const index = prDecisionIndex(mockViews(), VIEWER);
    const shown = applyPrDecisions(snapshot, index);
    // A pull request of the viewer's decisions that did not need them before.
    const quiet = snapshot.projects[0].prs.find((p) => !p.needsMe && marksFor(index, p).some((m) => m.mine))!;
    expect(quiet).toBeDefined();
    const pr = shown.projects[0].prs.find((p) => p.id === quiet.id)!;
    expect(pr.needsMe).toBe(true);
    expect(pr.needsMeReason).toBe(DECIDE_STEP);
    expect(pr.nextStep).toEqual({ stage: DECISION_STAGE, label: DECIDE_STEP, detail: expect.stringMatching(/^D-\d+: .+\?$/), actor: "author" });
    expect(matchesView(pr, { kind: "needsMe" })).toBe(true);
    const after = prsForView(shown, { kind: "needsMe" }).map((p) => p.id);
    expect(after).toEqual(expect.arrayContaining(before));
    expect(viewCounts(shown).needsMe).toBeGreaterThan(viewCounts(snapshot).needsMe);
  });

  it("should keep \"Your move: decide\" as it is when the gate also wants the self-review", () => {
    const snapshot = mockSnapshot();
    const wanted = snapshot.projects[0].prs.find((p) => p.selfReview.state === "wanted")!;
    const decided = { ...wanted, nextStep: { stage: DECISION_STAGE, label: DECIDE_STEP, detail: null, actor: "author" as const } };
    expect(rowNextStepWithCue(decided, DECIDE_STEP)).toBe(DECIDE_STEP);
    expect(rowNextStepWithCue(wanted, "Your move")).toBe("Your move: self-review");
  });

  it("should keep a reason the pull request already had for needing the viewer", () => {
    const snapshot = mockSnapshot();
    const original = snapshot.projects[0].prs.find((p) => p.number === 6022)!;
    expect(original.needsMeReason).toBe("CI failing");
    const shown = applyPrDecisions(snapshot, prDecisionIndex(mockViews(), VIEWER));
    expect(shown.projects[0].prs.find((p) => p.number === 6022)!.needsMeReason).toBe("CI failing");
  });

  it("should leave a pull request that waits on someone else's decision as it was", () => {
    const snapshot = mockSnapshot();
    const shown = applyPrDecisions(snapshot, prDecisionIndex(mockViews(), VIEWER));
    const before = snapshot.projects[0].prs.find((p) => p.number === 5750)!;
    expect(shown.projects[0].prs.find((p) => p.number === 5750)).toBe(before);
    // Projects with nothing to change keep their identity.
    expect(shown.projects[1]).toBe(snapshot.projects[1]);
  });
});

describe("the tag", () => {
  it("should say Decision for one and how many for several", () => {
    const one = [{ id: "D-1", question: "Which?", level: "low" as const, mine: true }];
    expect(tagLabel(one)).toBe("Decision");
    expect(tagTitle(one)).toBe("Waits on a decision. D-1: Which? (yours)");
    expect(tagLabel([...one, { ...one[0], id: "D-2", mine: false }])).toBe("2 decisions");
  });

  it("should key a pull request by lower-case repository and number", () => {
    expect(prKey("DashPay/Platform", 5)).toBe("dashpay/platform#5");
  });
});
