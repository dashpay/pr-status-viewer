import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { mockViews } from "../mock/mockApi";
import { DecisionRow } from "./DecisionRow";

const row = (id: string) =>
  render(<DecisionRow view={mockViews().find((v) => v.decision.id === id)!} now={Date.now()} onOpen={vi.fn()} showStatus />);

describe("a decision in a list", () => {
  it("should say in words that an agent closed it, and for whom", () => {
    row("D-7");
    expect(screen.getByRole("button")).toHaveAccessibleName(/Should the test helper be renamed\? Closed by an agent D-7· Not a decision/);
    expect(screen.getByText("Closed by an agent")).toHaveAttribute("title", "Closed by an agent for QuantumExplorer");
  });

  it("should say nothing of the kind when a person closed it, or while it is open", () => {
    row("D-8");
    row("D-12");
    expect(screen.queryByText("Closed by an agent")).toBeNull();
  });
});
