import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { renderDecisions } from "../testUtils";
import { NeedsMe } from "./NeedsMe";

const rows = () => Array.from(document.querySelectorAll<HTMLElement>("[role='list'] [data-dl-row]"));
const row = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row="${id}"]`)!;

describe("Needs me", () => {
  it("should list the viewer's waiting decisions in the backend's order", async () => {
    const { decisions } = await renderDecisions(<NeedsMe />);
    const ids = rows().map((r) => r.dataset.dlRow);
    expect(ids).toEqual(decisions.getState().needsMe.map((v) => v.decision.id));
    expect(ids.slice(0, 3)).toEqual(["D-15", "D-14", "D-12"]);
    expect(screen.getByText("6 decisions waiting for you")).toBeInTheDocument();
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

  it("should fold the decisions not ready yet and the deferred ones away", async () => {
    const user = userEvent.setup();
    await renderDecisions(<NeedsMe />);
    const grading = screen.getByRole("button", { name: /^Grading 2, Not ready yet$/ });
    const deferred = screen.getByRole("button", { name: /^Deferred 1$/ });
    expect(grading).toHaveAttribute("aria-expanded", "false");
    expect(deferred).toHaveAttribute("aria-expanded", "false");
    expect(document.querySelector("[data-dl-row='D-17']")).toBeNull();
    await user.click(grading);
    expect(within(row("D-17")).getByText(/Grading/)).toBeInTheDocument();
    expect(within(row("D-17")).getByText("Not graded yet")).toBeInTheDocument();
    expect(row("D-18")).toHaveTextContent("Draft");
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
