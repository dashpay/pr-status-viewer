// The web page's dialogs are a chunk of their own. When that chunk cannot be
// fetched (a page left open across a release, or no network), a dialog that
// is asked for says so in one line and the rest of the page stays.
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { renderDecisions } from "../testUtils";
import { WebApp } from "./WebApp";

vi.mock("../components/DecisionsDialogs", () => {
  throw new Error("The chunk is gone.");
});

afterEach(() => {
  window.location.hash = "";
});

describe("the web page when its dialogs cannot be loaded", () => {
  it("should say so when a dialog is asked for and keep the rest of the page", async () => {
    const user = userEvent.setup();
    const { decisions } = await renderDecisions(<WebApp />, { mock: { mode: "web" }, initApp: false });
    expect(screen.getByRole("navigation", { name: "Decisions" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).toBeNull();

    await user.click(screen.getByRole("button", { name: "New decision" }));
    const dialog = await screen.findByRole("dialog", { name: "This part of the page could not be loaded" });
    expect(dialog).toHaveAccessibleDescription("Reload the page to use it.");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(decisions.getState().dialog).toBeNull();
    expect(screen.getByRole("navigation", { name: "Decisions" })).toBeInTheDocument();
  });
});
