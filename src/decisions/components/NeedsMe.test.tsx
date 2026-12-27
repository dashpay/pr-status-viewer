import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { renderDecisions } from "../testUtils";
import { NeedsMe } from "./NeedsMe";

/** The decisions waiting for the viewer. Expectations that need them are a list of their own, above. */
const rows = () => Array.from(document.querySelectorAll<HTMLElement>("[role='list'][aria-label='Decisions waiting for you'] [data-dl-row]"));
/** Every row of the screen, top to bottom. */
const allRows = () => Array.from(document.querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow);
const row = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row="${id}"]`)!;

describe("Needs me", () => {
  it("should list the viewer's waiting decisions in the backend's order", async () => {
    const { decisions } = await renderDecisions(<NeedsMe />);
    const ids = rows().map((r) => r.dataset.dlRow);
    expect(ids).toEqual(decisions.getState().needsMe.map((v) => v.decision.id));
    // D-14 and D-15 are both Critical: the lower number first, then D-12, which is High.
    expect(ids.slice(0, 3)).toEqual(["D-14", "D-15", "D-12"]);
    // The restricted ones come last, below every decision of the team.
    const restricted = ids.map((id) => id!.startsWith("L-"));
    expect(restricted.includes(true)).toBe(true);
    expect(restricted.indexOf(true)).toBe(restricted.lastIndexOf(false) + 1);
    expect(screen.getByText("8 decisions waiting for you")).toBeInTheDocument();
  });

  it("should put the expectations that need the viewer before every decision", async () => {
    const { decisions } = await renderDecisions(<NeedsMe />);
    const list = await screen.findByRole("list", { name: /^Expectations that need you/ });
    const expectations = Array.from(list.querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow);
    // Exactly the ones the backend says are critical for the viewer: one they
    // agreed to that is due soon, and two that wait on their answer.
    expect(expectations).toEqual(["E-7", "E-5", "E-4"]);
    expect(decisions.getState().needsMeExpectations.every((v) => v.criticalForMe)).toBe(true);
    // Questions for the viewer sit between the two; the decisions come last.
    const order = allRows();
    expect(order.slice(0, 3)).toEqual(expectations);
    expect(order.filter((id) => !id?.startsWith("E-") && !id?.startsWith("Q-"))).toEqual(decisions.getState().needsMe.map((v) => v.decision.id));
    expect(screen.getByRole("heading", { name: "Expectations that need you 3" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Decisions waiting for you 8" })).toBeInTheDocument();
    expect(screen.getByText("3 expectations need you")).toBeInTheDocument();

    const waiting = within(row("E-4"));
    expect(waiting.getByText("Not agreed yet")).toBeInTheDocument();
    expect(waiting.getByText("Answer overdue")).toBeInTheDocument();
    expect(row("E-4")).toHaveTextContent("lklimek expects it of you · Waits on you");
    expect(within(row("E-7")).getByText("On track")).toBeInTheDocument();
  });

  it("should list expectations first, then the questions for the viewer, then the decisions", async () => {
    const { decisions } = await renderDecisions(<NeedsMe />);
    const list = await screen.findByRole("list", { name: /^Questions for you/ });
    const questions = Array.from(list.querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow);
    // Exactly the ones the backend says wait on the viewer, newest first.
    expect(questions).toEqual(["Q-3", "Q-1"]);
    expect(decisions.getState().needsMeQuestions.every((v) => v.needsMe)).toBe(true);
    await screen.findByRole("list", { name: /^Expectations that need you/ });
    expect(allRows()).toEqual(["E-7", "E-5", "E-4", "Q-3", "Q-1", ...decisions.getState().needsMe.map((v) => v.decision.id)]);
    expect(
      screen
        .getAllByRole("heading", { level: 3 })
        .map((h) => h.textContent?.replace(/\s+/g, " ").trim())
        .slice(0, 3),
    ).toEqual(["Expectations that need you 3", "Questions for you 2", "Decisions waiting for you 8"]);
    expect(screen.getByText("2 questions for you")).toBeInTheDocument();

    // Each is marked with whom it is from, in words.
    const asked = within(row("Q-1"));
    expect(asked.getByText("Question from lklimek")).toBeInTheDocument();
    expect(asked.getByText("Asked")).toBeInTheDocument();
    expect(asked.getByText("Answer overdue")).toBeInTheDocument();
    expect(row("Q-1")).toHaveTextContent("Are we using ML-DSA-44 for voting keys?");
    expect(row("Q-1")).toHaveTextContent("lklimek asked you · Waits on you");
    // One the viewer asked that was asked back waits on the viewer too.
    expect(within(row("Q-3")).getByText("octo-dev asked back")).toBeInTheDocument();
    expect(within(row("Q-3")).getByText("Asked back")).toBeInTheDocument();
  });

  it("should open a question and come back to Needs me from it", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<NeedsMe />);
    await user.click(await waitFor(() => row("Q-1")));
    expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-1", back: { kind: "needsMe" } });
  });

  it("should not show the questions section once none waits on the viewer", async () => {
    const { api, decisions } = await renderDecisions(<NeedsMe />);
    await screen.findByRole("list", { name: /^Questions for you/ });
    await act(async () => {
      await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
      await api.moveQuestion("Q-3", { version: 2, move: "clarify", text: "ML-DSA-44 and Falcon-512." });
    });
    await waitFor(() => expect(decisions.getState().needsMeQuestions).toEqual([]));
    expect(screen.queryByRole("list", { name: /^Questions for you/ })).toBeNull();
    expect(screen.queryByRole("heading", { name: /^Questions for you/ })).toBeNull();
    expect(screen.queryByText(/questions? for you/)).toBeNull();
    // The expectations are still above the decisions.
    expect(allRows().slice(0, 4)).toEqual(["E-7", "E-5", "E-4", "D-14"]);
  });

  it("should open an expectation and come back to Needs me from it", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<NeedsMe />);
    await user.click(await waitFor(() => row("E-5")));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-5", back: { kind: "needsMe" } });
  });

  it("should not show the expectations section when none needs the viewer", async () => {
    const { api, decisions } = await renderDecisions(<NeedsMe />);
    await screen.findByRole("list", { name: /^Expectations that need you/ });
    // The viewer answers all three: two agreed far from their date, one reported as done.
    await act(async () => {
      await api.moveExpectation("E-4", { version: 1, move: "agree" });
      await api.moveExpectation("E-5", { version: 2, move: "accept" });
      await api.moveExpectation("E-7", { version: 2, move: "deliver", note: null });
    });
    await waitFor(() => expect(decisions.getState().needsMeExpectations).toEqual([]));
    expect(screen.queryByRole("list", { name: /^Expectations that need you/ })).toBeNull();
    expect(screen.queryByRole("heading", { name: /^Expectations that need you/ })).toBeNull();
    // The questions for the viewer are now the first list, so the decisions keep their heading.
    expect(allRows().slice(0, 3)).toEqual(["Q-3", "Q-1", "D-14"]);
    // Once those are answered too, the decisions stand alone, without a heading.
    await act(async () => {
      await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
      await api.moveQuestion("Q-3", { version: 2, move: "withdraw", reason: null });
    });
    await waitFor(() => expect(decisions.getState().needsMeQuestions).toEqual([]));
    expect(screen.queryByRole("heading", { name: /^Decisions waiting for you/ })).toBeNull();
    expect(allRows()[0]).toBe("D-14");
  });

  it("should show no expectations, and still the decisions on this Mac, while the team's service is away", async () => {
    await renderDecisions(<NeedsMe />, { mock: { state: "unreachable" } });
    expect(screen.queryByRole("list", { name: /^Expectations that need you/ })).toBeNull();
    expect(screen.queryByRole("list", { name: /^Questions for you/ })).toBeNull();
    expect(allRows()).toEqual(["L-3"]);
  });

  it("should give each row its importance, marks, what it frees, age and the picks, in words", async () => {
    await renderDecisions(<NeedsMe />);
    const d15 = within(row("D-15"));
    expect(d15.getByText("Critical")).toBeInTheDocument();
    expect(d15.getByText("Cannot be undone")).toBeInTheDocument();
    expect(d15.getByText(/Frees: 2 pull requests, 1 thread/)).toBeInTheDocument();
    expect(d15.getByText(/Filed 1 d ago/)).toBeInTheDocument();
    expect(d15.getByText(/Due in 3 d/)).toBeInTheDocument();
    expect(d15.getByText("Author agrees")).toBeInTheDocument();

    const d12 = within(row("D-12"));
    expect(d12.getByText("High")).toBeInTheDocument();
    expect(d12.getByText(/Grader picks B/)).toBeInTheDocument();
    expect(d12.getByText("Grade B")).toBeInTheDocument();
    expect(d12.getByText("Author picks A")).toBeInTheDocument();

    expect(within(row("D-16")).getByText("Grading out of date")).toBeInTheDocument();
    expect(within(row("D-23")).getByText("Low")).toBeInTheDocument();
    expect(within(row("D-23")).getByText(/Frees nothing right now/)).toBeInTheDocument();
    expect(within(row("L-3")).getByText("Only on this Mac")).toBeInTheDocument();
    expect(within(row("D-12")).queryByText("Only on this Mac")).not.toBeInTheDocument();
  });

  it("should list a decision nobody asked to grade with the author's pick, and fold the deferred ones away", async () => {
    const user = userEvent.setup();
    await renderDecisions(<NeedsMe />);
    // Filed decisions wait for their decider at once, graded or not.
    expect(within(row("D-17")).getByText("Author picks A, not graded")).toBeInTheDocument();
    expect(within(row("D-18")).getByText("No pick, not graded")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Grading/ })).toBeNull();
    const deferred = screen.getByRole("button", { name: /^Deferred 1$/ });
    expect(deferred).toHaveAttribute("aria-expanded", "false");
    expect(document.querySelector("[data-dl-row='D-19']")).toBeNull();
    await user.click(deferred);
    expect(row("D-19")).toHaveTextContent("Deferred until the 5.2 release");
  });

  it("should open a decision and come back to Needs me from it", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<NeedsMe />);
    await user.click(row("D-12"));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-12", back: { kind: "needsMe" } });
  });

  it("should move between rows with the arrow keys and j and k", async () => {
    await renderDecisions(<NeedsMe />);
    const [first, second] = rows();
    act(() => first.focus());
    fireEvent.keyDown(first, { key: "ArrowDown" });
    expect(document.activeElement).toBe(second);
    fireEvent.keyDown(second, { key: "k" });
    expect(document.activeElement).toBe(first);
  });

  it("should say so calmly when nothing waits", async () => {
    await renderDecisions(<NeedsMe />, { mock: { state: "empty" } });
    expect(screen.getByRole("status")).toHaveTextContent("Nothing is waiting on you.");
    expect(screen.queryByRole("button", { name: /Grading/ })).toBeNull();
  });

  it("should open the new-decision form", async () => {
    const user = userEvent.setup();
    const { decisions } = await renderDecisions(<NeedsMe />);
    await user.click(screen.getByRole("button", { name: "New decision" }));
    expect(decisions.getState().dialog).toEqual({ kind: "new" });
  });
});
