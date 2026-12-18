// "Why it slipped" is a chunk of its own. When that chunk cannot be fetched
// (a web page left open across a release, or no network), the section says
// so in one line and the rest of the epic's page stays.
import { screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ROADMAP } from "../nav";
import { renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";

vi.mock("./WhyItSlipped", () => {
  throw new Error("The chunk is gone.");
});

describe("the epic page when why it slipped cannot be loaded", () => {
  it("should say so in one line and keep the rest of the page", async () => {
    await renderDecisions(<DecisionsArea />, { screen: { kind: "epic", id: "R-1", back: ROADMAP } });
    await screen.findByRole("heading", { level: 2, name: "Epic: post-quantum identity keys" });
    const why = await screen.findByRole("region", { name: "Why it slipped" });
    expect(within(why).getByRole("status")).toHaveTextContent("This part of the page could not be loaded. Reload the page to see it.");
    expect(screen.getByRole("region", { name: "In its way" })).toBeInTheDocument();
  });
});
