import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { NEEDS_ME } from "../nav";
import { renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";

const TRUST = "Not sure, trusting AI grading";
const CHANGED = "This decision changed while you had it open, so it now shows the latest version.";

async function decide(id: string, choose: string) {
  const user = userEvent.setup();
  const rendered = await renderDecisions(<DecisionsArea />, { screen: { kind: "decision", id, back: NEEDS_ME } });
  await user.click(screen.getByRole("button", { name: choose }));
  const sheet = screen.getByRole("dialog", { name: "Decide" });
  return { user, sheet, ...rendered };
}

const preview = (sheet: HTMLElement) => within(sheet).getByRole("region", { name: "What will run" });

describe("the deciding sheet", () => {
  it("should show what the chosen answer runs before anything is recorded", async () => {
    const { user, sheet, decisions } = await decide("D-12", "Choose B");
    expect(within(sheet).getByRole("radio", { name: "B Rename it now" })).toBeChecked();
    await waitFor(() => expect(preview(sheet)).toHaveTextContent("Choosing B messages 1 thread, starts 1 new thread and posts 2 comments."));
    const steps = within(preview(sheet)).getAllByRole("listitem").map((li) => li.textContent);
    expect(steps).toContain("Message the waiting T3 Code thread thr_8f2c with the answer");
    expect(steps).toContain("Start a new thread “Rename the SDK fetch call” in /Users/sam/src/platform, from v5.2-dev, with claude-fable-5-2 at high effort");
    expect(steps).toContain("Comment the answer on dashpay/platform#6022");
    // Another answer runs another plan: the prepared work is skipped for A.
    await user.click(within(sheet).getByRole("radio", { name: "A Keep the old name" }));
    await waitFor(() => expect(preview(sheet)).toHaveTextContent("Choosing A messages 1 thread and posts 2 comments."));
    expect(decisions.getState().views["D-12"].decision.status.state).toBe("needsYou");
  });

  it("should record first, then show the planned actions to run now or later", async () => {
    const { user, sheet, decisions } = await decide("D-12", "Choose B");
    await user.type(within(sheet).getByRole("textbox", { name: /Note/ }), "Rename it this week.");
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    const recorded = await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(recorded).toHaveTextContent("Choosing B messages 1 thread, starts 1 new thread and posts 2 comments.");
    expect(within(recorded).getByRole("list", { name: "Planned actions" }).children).toHaveLength(4);
    const d = decisions.getState().views["D-12"].decision;
    expect(d.status.state).toBe("decided");
    expect(d.outcome).toMatchObject({ answer: { kind: "option", option: "B" }, note: "Rename it this week." });
    expect(decisions.getState().actions["D-12"].every((a) => a.action.state.state === "awaitingConfirmation")).toBe(true);

    await user.click(within(recorded).getByRole("button", { name: "Not now" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    // They wait, and the page offers them again.
    expect(screen.getByRole("button", { name: "Run the planned actions" })).toBeInTheDocument();
  });

  it("should run the planned actions at once when asked", async () => {
    const { user, sheet, decisions } = await decide("D-12", "Choose B");
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    const recorded = await screen.findByRole("dialog", { name: "Answer recorded" });
    await user.click(within(recorded).getByRole("button", { name: "Run these now" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(decisions.getState().actions["D-12"].every((a) => a.action.state.state === "planned")).toBe(true);
  });

  it("should ask for the option's id to be typed when the decision cannot be undone", async () => {
    const { user, sheet, decisions } = await decide("D-15", "Choose A");
    const record = within(sheet).getByRole("button", { name: "Record this answer" });
    expect(within(sheet).getByText(/This decision cannot be undone\. Type/)).toHaveTextContent("This decision cannot be undone. Type A to record it.");
    expect(record).toBeDisabled();
    const field = within(sheet).getByRole("textbox", { name: "Type A to confirm" });
    await user.type(field, "B");
    expect(record).toBeDisabled();
    await user.clear(field);
    await user.type(field, "a");
    expect(record).toBeEnabled();
    await user.click(record);
    await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(decisions.getState().views["D-15"].decision.outcome?.answer).toEqual({ kind: "option", option: "A" });
  });

  it("should ask for the word for an answer in the decider's own words", async () => {
    const { user, sheet } = await decide("D-15", "Give another answer");
    expect(preview(sheet)).toHaveTextContent("Type your answer to see what it runs.");
    await user.type(within(sheet).getByRole("textbox", { name: "Your answer, in your words" }), "Cap at 128 keys.");
    await waitFor(() => expect(preview(sheet)).toHaveTextContent(/^What will runYour answer /));
    const record = within(sheet).getByRole("button", { name: "Record this answer" });
    expect(record).toBeDisabled();
    await user.type(within(sheet).getByRole("textbox", { name: "Type decide to confirm" }), "decide");
    expect(record).toBeEnabled();
  });

  it("should not record an answer in the decider's words until there are words", async () => {
    const { user, sheet } = await decide("D-12", "Give another answer");
    const record = within(sheet).getByRole("button", { name: "Record this answer" });
    expect(record).toBeDisabled();
    await user.type(within(sheet).getByRole("textbox", { name: "Your answer, in your words" }), "Ask again in March.");
    expect(record).toBeEnabled();
  });

  it("should record the grader's pick as an answer that trusted the grading", async () => {
    const { user, sheet, api, decisions } = await decide("D-12", "Choose A");
    const sent: unknown[] = [];
    const real = api.recordOutcome.bind(api);
    api.recordOutcome = (id, request) => {
      sent.push(request);
      return real(id, request);
    };
    const trust = within(sheet).getByRole("radio", { name: TRUST });
    expect(trust).toBeEnabled();
    expect(trust).toHaveAccessibleDescription(/^Records the grader's pick, B, “Rename it now” \(grade [A-F], high confidence\), and says that you went with the grading\./);
    await user.click(trust);
    // It runs what the grader's option runs.
    await waitFor(() => expect(preview(sheet)).toHaveTextContent("Choosing B messages 1 thread, starts 1 new thread and posts 2 comments."));
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    const recorded = await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(within(recorded).queryByRole("alert")).toBeNull();
    expect(sent).toEqual([{ expectedVersion: 4, answer: { kind: "option", option: "B" }, note: null, trustedGrading: true }]);
    expect(decisions.getState().views["D-12"].decision.outcome).toMatchObject({ answer: { kind: "option", option: "B" }, trustedGrading: true });

    await user.click(within(recorded).getByRole("button", { name: "Not now" }));
    const answer = screen.getByRole("region", { name: "The answer" });
    expect(answer).toHaveTextContent("B, “Rename it now”");
    expect(within(answer).getByText(TRUST)).toBeInTheDocument();
    await waitFor(() =>
      expect(decisions.getState().history["D-12"].some((e) => e.event.summary === 'Answered: option B, "Rename it now" (not sure, trusting AI grading).')).toBe(true),
    );
  });

  it("should send an ordinary answer without the trust in the grading", async () => {
    const { user, sheet, api, decisions } = await decide("D-12", "Choose B");
    const sent: unknown[] = [];
    const real = api.recordOutcome.bind(api);
    api.recordOutcome = (id, request) => {
      sent.push(request);
      return real(id, request);
    };
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(sent).toEqual([{ expectedVersion: 4, answer: { kind: "option", option: "B" }, note: null }]);
    expect(decisions.getState().views["D-12"].decision.outcome?.trustedGrading).toBeUndefined();
    expect(within(screen.getByRole("region", { name: "The answer" })).queryByText(TRUST)).toBeNull();
  });

  it("should not offer to trust a grading that is not there", async () => {
    const { user, sheet } = await decide("D-17", "Give another answer");
    const trust = within(sheet).getByRole("radio", { name: TRUST });
    expect(trust).toBeDisabled();
    expect(trust).toHaveAccessibleDescription("Nothing has graded this decision yet. Ask for a grading to use this.");
    await user.click(trust);
    expect(trust).not.toBeChecked();
  });

  it("should ask for the grader's option to be typed when trusting the grading cannot be undone", async () => {
    const { user, sheet, decisions } = await decide("D-15", "Give another answer");
    await user.click(within(sheet).getByRole("radio", { name: TRUST }));
    const record = within(sheet).getByRole("button", { name: "Record this answer" });
    expect(within(sheet).getByText(/This decision cannot be undone\. Type/)).toHaveTextContent("This decision cannot be undone. Type A to record it.");
    expect(record).toBeDisabled();
    await user.type(within(sheet).getByRole("textbox", { name: "Type A to confirm" }), "a");
    expect(record).toBeEnabled();
    await user.click(record);
    await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(decisions.getState().views["D-15"].decision.outcome).toMatchObject({ answer: { kind: "option", option: "A" }, trustedGrading: true });
  });

  it("should say so when the register recorded the answer without the trust in the grading", async () => {
    const { user, sheet, api } = await decide("D-12", "Choose A");
    // A register from before this choice does not know the field, and drops it.
    const real = api.recordOutcome.bind(api);
    api.recordOutcome = (id, request) => real(id, { expectedVersion: request.expectedVersion, answer: request.answer, note: request.note });
    await user.click(within(sheet).getByRole("radio", { name: TRUST }));
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    const recorded = await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(within(recorded).getByRole("alert")).toHaveTextContent(
      "The answer was recorded, but not as “Not sure, trusting AI grading”: this register is from before that choice. Say so in a comment if it matters.",
    );
  });

  it("should say plainly that the decision changed while deciding, and record against the new version after", async () => {
    const { user, sheet, api, decisions } = await decide("D-12", "Choose B");
    act(() => api.simulateEdit("D-12", false));
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    expect(await within(sheet).findByRole("alert")).toHaveTextContent(`${CHANGED} Check it, then record your answer again.`);
    expect(decisions.getState().views["D-12"].decision.status.state).toBe("needsYou");
    await waitFor(() => expect(decisions.getState().views["D-12"].decision.version).toBe(5));
    await user.click(within(sheet).getByRole("button", { name: "Record this answer" }));
    await screen.findByRole("dialog", { name: "Answer recorded" });
    expect(decisions.getState().views["D-12"].decision.status.state).toBe("decided");
  });
});
