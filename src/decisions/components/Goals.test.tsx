import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { renderDecisions } from "../testUtils";
import { Goals } from "./Goals";

describe("Goals", () => {
  it("should put the three decisions that free the most first, as the backend orders them", async () => {
    const { api } = await renderDecisions(<Goals />);
    const first = await screen.findByRole("region", { name: "Decide these first" });
    const { topDecisions } = await api.goals();
    expect(topDecisions).toHaveLength(3);
    await waitFor(() =>
      expect(Array.from(first.querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow)).toEqual(topDecisions),
    );
  });

  it("should show each goal's next step, the decisions in its way and its pull requests", async () => {
    await renderDecisions(<Goals />);
    const epic = await screen.findByRole("region", { name: /5\.2 roadmap: SDK/ });
    expect(epic).toHaveTextContent("Next step Decide D-12: it frees a pull request, a thread and the rename.");
    expect(within(epic).getByText("Yours")).toBeInTheDocument();
    await waitFor(() => expect(epic.querySelector("[data-dl-row='D-12']")).not.toBeNull());
    // A pull request the app lists is its row; one it does not is a link with what is known.
    expect(epic.querySelector("[data-pr-row='dashpay/platform#6022']")).not.toBeNull();
    expect(within(epic).getByRole("link", { name: "dashpay/platform#6101" })).toHaveAttribute("href", "https://github.com/dashpay/platform/pull/6101");
    const quorums = screen.getByRole("region", { name: /Quorums on BLS24-509/ });
    expect(quorums).toHaveTextContent("Nothing is waiting on you here.");
    expect(quorums).toHaveTextContent("None.");
  });
});
