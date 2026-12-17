import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { QUESTIONS_NEED_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { AskedQuestions } from "./AskedQuestions";

const row = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row="${id}"]`)!;
/** The sections shown, top to bottom, each with the ids of its rows. */
const sections = () =>
  screen
    .getAllByRole("region")
    .filter((r) => r.classList.contains("dl-fold"))
    .map((r) => [
      within(r).getByRole("heading").textContent?.replace(/\s+/g, " ").trim(),
      Array.from(r.querySelectorAll<HTMLElement>("[data-dl-row]")).map((x) => x.dataset.dlRow),
    ]);

async function open(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<AskedQuestions />, options);
  await waitFor(() => expect(rendered.decisions.getState().questionList.loaded).toBe(true));
  return rendered;
}

describe("the Questions list", () => {
  it("should show the open ones in three sections, in order, each only when it has rows", async () => {
    await open();
    expect(sections()).toEqual([
      ["Waiting on you 2", ["Q-3", "Q-1"]],
      ["You asked 1", ["Q-5"]],
      ["Everyone else's 1", ["Q-4"]],
    ]);
    expect(screen.getByText("4 questions open")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Closed" })).toHaveAttribute("aria-pressed", "false");
  });

  it("should give each row its id, the question, who asked whom, where it stands in words and whose answer it waits on", async () => {
    await open();
    const waiting = row("Q-1");
    expect(within(waiting).getByText("Q-1")).toBeInTheDocument();
    expect(within(waiting).getByText("Are we using ML-DSA-44 for voting keys?")).toBeInTheDocument();
    expect(within(waiting).getByText("Asked")).toBeInTheDocument();
    expect(waiting).toHaveTextContent("lklimek asked you · Waits on you");
    // It has waited three days.
    expect(within(waiting).getByText("Answer overdue")).toBeInTheDocument();
    // Not answered: no answer is shown.
    expect(waiting).not.toHaveTextContent("Answer Yes");

    const back = row("Q-3");
    expect(within(back).getByText("Asked back")).toBeInTheDocument();
    expect(back).toHaveTextContent("You asked octo-dev · Waits on you");
    expect(within(back).queryByText("Answer overdue")).toBeNull();
    // A team shows with whoever answers for it.
    expect(row("Q-5")).toHaveTextContent("You asked the mobile team (lklimek) · Waits on lklimek");
    expect(row("Q-4")).toHaveTextContent("lklimek asked shumkov · Waits on shumkov");
  });

  it("should switch to the closed ones, each with its answer in short", async () => {
    const user = userEvent.setup();
    const { decisions } = await open();
    await user.click(screen.getByRole("button", { name: "Closed" }));
    await waitFor(() => expect(decisions.getState().questionList).toMatchObject({ show: "closed", loading: false }));
    expect(sections()).toEqual([
      ["You asked 2", ["Q-7", "Q-2"]],
      ["Everyone else's 1", ["Q-6"]],
    ]);
    expect(within(row("Q-2")).getByText("Answered")).toBeInTheDocument();
    expect(row("Q-2")).toHaveTextContent("Answer No. Neither caller is released yet");
    expect(row("Q-2")).not.toHaveTextContent("Waits on");
    // A choice with its note.
    expect(row("Q-6")).toHaveTextContent("Answer Yes: They hold most of the stake.");
    expect(within(row("Q-7")).getByText("Withdrawn")).toBeInTheDocument();
    expect(row("Q-7")).not.toHaveTextContent("Answer ");
    expect(screen.getByText("3 questions closed")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Closed" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Open" }));
    await waitFor(() => expect(row("Q-1")).not.toBeNull());
  });

  it("should open a question, with the list to come back to", async () => {
    const user = userEvent.setup();
    const { app } = await open();
    await user.click(row("Q-1"));
    expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-1", back: { kind: "questions" } });
  });

  it("should open the ask form", async () => {
    const user = userEvent.setup();
    const { decisions } = await open();
    await user.click(screen.getByRole("button", { name: "Ask a question" }));
    expect(decisions.getState().dialog).toEqual({ kind: "askQuestion" });
  });

  it("should read the list again when a question changes", async () => {
    const { api } = await open();
    // The viewer answers Q-1 somewhere else, and the team's lead answers Q-5: both leave the open list.
    await act(async () => {
      await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
      await api.moveQuestionAs("lklimek", "Q-5", { move: "answer", choice: 1, text: null });
    });
    await waitFor(() =>
      expect(sections()).toEqual([
        ["Waiting on you 1", ["Q-3"]],
        ["Everyone else's 1", ["Q-4"]],
      ]),
    );
    expect(screen.getByText("2 questions open")).toBeInTheDocument();
  });

  it("should say in one plain line that questions need the team's service, not in a dialog", async () => {
    await open({ mock: { state: "unreachable" } });
    expect(screen.getByRole("status")).toHaveTextContent(QUESTIONS_NEED_SERVICE);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.querySelector("[data-dl-row]")).toBeNull();
    // There is nobody to ask without it.
    expect(screen.queryByRole("button", { name: "Ask a question" })).toBeNull();
  });

  it("should say the same when the app is signed out of the service", async () => {
    await open({ mock: { state: "signedOut" } });
    expect(screen.getByRole("status")).toHaveTextContent(QUESTIONS_NEED_SERVICE);
  });

  it("should say so calmly when there is none", async () => {
    await open({ mock: { state: "empty" } });
    expect(screen.getByRole("status")).toHaveTextContent("No question is open.");
    expect(screen.getByRole("button", { name: "Ask a question" })).toBeInTheDocument();
  });

  it("should list the same rows in the phone layout", async () => {
    const { app } = await open({ appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    expect(sections().map((s) => s[0])).toEqual(["Waiting on you 2", "You asked 1", "Everyone else's 1"]);
    expect(within(row("Q-1")).getByText("Asked")).toBeInTheDocument();
  });
});
