import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { NEEDS_ME } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import type { Event, LogEntry } from "../types";
import { DecisionsArea } from "./DecisionsArea";
import { exchanges } from "./Questions";

const open = (id: string, options: Parameters<typeof renderDecisions>[1] = {}) =>
  renderDecisions(<DecisionsArea />, { screen: { kind: "decision", id, back: NEEDS_ME }, ...options });

const panel = () => screen.getByRole("region", { name: "Ask the grader" });
const box = () => within(panel()).getByRole("textbox", { name: "Your question for the grader" });

const comment = (id: string, kind: "question" | "reply" | null, text: string): LogEntry => ({
  event: {
    id,
    decision: "D-1",
    who: { login: "ana", thread: kind === "reply" ? "thr_grade" : null },
    at: "2026-12-16T10:00:00Z",
    kind: "commented",
    summary: text,
    detail: kind ? { text, kind } : { text },
  } satisfies Event,
  question: "Which host?",
  project: null,
  area: null,
});

describe("asking the grader", () => {
  it("should group each question with the replies that follow it, and leave notes out", () => {
    const grouped = exchanges([
      comment("e1", "reply", "An early reply."),
      comment("e2", "question", "First?"),
      comment("e3", null, "A note for the team."),
      comment("e4", "reply", "First reply."),
      comment("e5", "reply", "More on the first."),
      comment("e6", "question", "Second?"),
    ]);
    expect(grouped.map((x) => [x.question?.id ?? null, x.replies.map((r) => r.id)])).toEqual([
      [null, ["e1"]],
      ["e2", ["e4", "e5"]],
      ["e6", []],
    ]);
  });

  it("should show a question with the grader's reply under it, and one line for each in the history", async () => {
    await open("D-12");
    expect(within(panel()).getByText("How many callers outside the SDK use the old name today?")).toBeInTheDocument();
    expect(within(panel()).getByText(/Three: two in the wallet and one in the example app/)).toBeInTheDocument();
    expect(panel()).toHaveTextContent("The grader in thread thr_grade_12");
    expect(panel()).toHaveTextContent("It helps you work it out; the decision stays yours.");
    const history = screen.getByRole("region", { name: "History" });
    expect(within(history).getByText("Asked the grader a question.")).toBeInTheDocument();
    expect(within(history).getByText("Replied to a question, as the grader.")).toBeInTheDocument();
    expect(within(history).queryByText(/Three: two in the wallet/)).toBeNull();
    // A plain comment keeps its text there.
    expect(within(history).getByText(/The rename also touches the JS SDK's wrapper/)).toBeInTheDocument();
  });

  it("should not send while the runner is off, and say how to turn it on", async () => {
    const user = userEvent.setup();
    await open("D-12");
    await user.type(box(), "Why B?");
    expect(within(panel()).getByRole("button", { name: "Ask" })).toBeDisabled();
    expect(panel()).toHaveTextContent("Turn on “This computer carries out decisions” in the Decisions settings to ask.");
  });

  it("should put the question on the page at once and wait for the reply", async () => {
    const user = userEvent.setup();
    const { decisions, api } = await open("D-12");
    await act(async () => {
      await decisions.getState().setRunner({ ...(await api.runnerSettings()), enabled: true });
    });
    await user.type(box(), "  Which option is easier to undo?  ");
    await user.click(within(panel()).getByRole("button", { name: "Ask" }));
    await waitFor(() => expect(within(panel()).getByText("Which option is easier to undo?")).toBeInTheDocument());
    expect(box()).toHaveValue("");
    expect(within(panel()).getByRole("status")).toHaveTextContent("No reply yet.");
  });

  it("should show the grader's reply when it arrives", async () => {
    const user = userEvent.setup();
    const { decisions, api } = await open("D-12", { mock: { simulateRunner: true } });
    await act(async () => {
      await decisions.getState().setRunner({ ...(await api.runnerSettings()), enabled: true });
    });
    await user.type(box(), "Which option is easier to undo?");
    await user.click(within(panel()).getByRole("button", { name: "Ask" }));
    await waitFor(() => expect(within(panel()).getByText(/Neither is released yet/)).toBeInTheDocument(), { timeout: 5000 });
    expect(within(panel()).queryByRole("status")).toBeNull();
  }, 10_000);

  it("should say the grader cannot be asked before it has graded", async () => {
    await open("D-17");
    expect(panel()).toHaveTextContent("The grader can be asked once it has graded this decision.");
    expect(within(panel()).queryByRole("textbox")).toBeNull();
  });

  it("should show what was asked on a phone, without the box to ask", async () => {
    await open("D-12", { appInfo: PHONE });
    expect(within(panel()).getByText("How many callers outside the SDK use the old name today?")).toBeInTheDocument();
    expect(within(panel()).queryByRole("textbox")).toBeNull();
  });
});
