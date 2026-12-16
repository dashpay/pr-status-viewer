import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { renderDecisions } from "../testUtils";
import { WebApp } from "./WebApp";

afterEach(() => {
  window.location.hash = "";
});

const web = (state?: "signedOut") => renderDecisions(<WebApp />, { mock: { mode: "web", state }, initApp: false });

describe("the web page", () => {
  it("should show a signed-out visitor only the way to sign in", async () => {
    await web("signedOut");
    expect(screen.getByRole("heading", { name: "Sign in to see the team's decisions" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Sign in with GitHub" })).toHaveAttribute("href", "/auth/login");
    expect(screen.queryByRole("navigation", { name: "Decisions" })).toBeNull();
    expect(screen.queryByRole("button", { name: "New decision" })).toBeNull();
  });

  it("should offer Needs me, the team log and the inbox, and nothing of the app's", async () => {
    await web();
    const nav = within(screen.getByRole("navigation", { name: "Decisions" }));
    expect(nav.getAllByRole("link").map((l) => l.getAttribute("href"))).toEqual(["#/needs-me", "#/log", "#/inbox"]);
    expect(nav.getByRole("link", { name: /^Needs me/ })).toHaveAttribute("aria-current", "page");
    // No restricted decisions, no goals, no runner.
    expect(document.querySelector("[data-dl-row='L-3']")).toBeNull();
    expect(screen.queryByText("Only on this Mac")).toBeNull();
    expect(nav.queryByRole("link", { name: "Goals" })).toBeNull();
  });

  it("should follow the address's hash, and write it when a decision opens", async () => {
    const user = userEvent.setup();
    const { app } = await web();
    await waitFor(() => expect(window.location.hash).toBe("#/needs-me"));
    await user.click(document.querySelector<HTMLElement>("[data-dl-row='D-15']")!);
    await waitFor(() => expect(window.location.hash).toBe("#/d/D-15"));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-15", back: { kind: "needsMe" } });
    act(() => {
      window.location.hash = "#/log";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "log" }));
    expect(screen.getByRole("region", { name: "Team log" })).toBeInTheDocument();
    act(() => {
      window.location.hash = "#/d/D-12";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-12", back: { kind: "log" } }));
    expect(await screen.findByRole("heading", { level: 2, name: "Should the SDK's fetch call be renamed before 5.2?" })).toBeInTheDocument();
  });

  it("should offer people and devices in its settings, without the app's own parts", async () => {
    const user = userEvent.setup();
    await web();
    await user.click(screen.getByRole("button", { name: "Settings" }));
    const dialog = screen.getByRole("dialog", { name: "Decisions settings" });
    expect(within(dialog).getByRole("region", { name: "Your devices" })).toBeInTheDocument();
    expect(within(dialog).getByRole("region", { name: "People who may sign in" })).toBeInTheDocument();
    expect(within(dialog).queryByRole("switch")).toBeNull();
    expect(within(dialog).queryByLabelText("Address")).toBeNull();
  });
});
