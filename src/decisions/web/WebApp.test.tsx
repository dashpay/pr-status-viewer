import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { renderDecisions } from "../testUtils";
import { WebApp } from "./WebApp";

/** The list row of this id, once it is on screen. It waits: a row that is not there yet is tried again. */
function shownRow(id: string): Promise<HTMLElement> {
  return waitFor(() => {
    const row = document.querySelector<HTMLElement>(`[data-dl-row='${id}']`);
    if (!row) throw new Error(`The row ${id} is not on screen.`);
    return row;
  });
}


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

  it("should offer Needs me, Expectations, Questions, the Roadmap, Meetings, Goals, the team log and the inbox, and nothing of the app's", async () => {
    await web();
    const nav = within(screen.getByRole("navigation", { name: "Decisions" }));
    expect(nav.getAllByRole("link").map((l) => l.getAttribute("href"))).toEqual([
      "#/needs-me",
      "#/expectations",
      "#/questions",
      "#/roadmap",
      "#/meetings",
      "#/goals",
      "#/log",
      "#/inbox",
    ]);
    expect(nav.getByRole("link", { name: /^Needs me/ })).toHaveAttribute("aria-current", "page");
    // No restricted decisions and no runner. Goals is the roadmap's, so the page has it.
    expect(document.querySelector("[data-dl-row='L-3']")).toBeNull();
    expect(screen.queryByText("Only on this Mac")).toBeNull();
    expect(nav.getByRole("link", { name: "Goals" })).toHaveAttribute("href", "#/goals");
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

  it("should follow the hash to the Meetings list and to one meeting, where drafts are confirmed, edited and discarded, and nothing acts on a computer", async () => {
    const user = userEvent.setup();
    const { app } = await web();
    const nav = within(screen.getByRole("navigation", { name: "Decisions" }));
    await waitFor(() => expect(nav.getByRole("link", { name: /^Meetings/ })).toHaveAccessibleName(/^Meetings\s*5\s*drafts waiting$/));
    act(() => {
      window.location.hash = "#/meetings";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "meetings" }));
    expect(await screen.findByRole("region", { name: "Meetings" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Bring in a meeting" })).toBeNull();
    expect(screen.queryByRole("region", { name: /On this computer/ })).toBeNull();
    await user.click(await shownRow("M-4"));
    await waitFor(() => expect(window.location.hash).toBe("#/m/M-4"));
    expect(await screen.findByRole("heading", { level: 2, name: "Platform standup" })).toBeInTheDocument();
    const draft = await waitFor(() => document.querySelector<HTMLElement>("[data-draft='d1']")!);
    for (const name of ["Confirm", "Edit", "Discard"]) expect(within(draft).getByRole("button", { name })).toBeInTheDocument();
  });

  it("should follow the hash to the Expectations list and to one expectation, and write it when one opens", async () => {
    const user = userEvent.setup();
    const { app } = await web();
    act(() => {
      window.location.hash = "#/expectations";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "expectations" }));
    expect(within(screen.getByRole("navigation", { name: "Decisions" })).getByRole("link", { name: /^Expectations/ })).toHaveAttribute("aria-current", "page");
    await user.click(await shownRow("E-4"));
    await waitFor(() => expect(window.location.hash).toBe("#/e/E-4"));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-4", back: { kind: "expectations" } });
    expect(await screen.findByRole("heading", { level: 2, name: "The 5.2 release notes are reviewed." })).toBeInTheDocument();
    // A link to one expectation opens it, and Back goes to the list that was showing.
    act(() => {
      window.location.hash = "#/e/E-1";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-1", back: { kind: "expectations" } }));
    await user.click(screen.getByRole("button", { name: "Expectations" }));
    await waitFor(() => expect(window.location.hash).toBe("#/expectations"));
  });

  it("should follow the hash to the Questions list and to one question, and write it when one opens", async () => {
    const user = userEvent.setup();
    const { app } = await web();
    act(() => {
      window.location.hash = "#/questions";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "questions" }));
    const link = within(screen.getByRole("navigation", { name: "Decisions" })).getByRole("link", { name: /^Questions/ });
    expect(link).toHaveAttribute("aria-current", "page");
    // The count says what it counts, as the other links' counts do.
    await waitFor(() => expect(link).toHaveTextContent(/^Questions\s*2\s*that wait on you$/));
    await user.click(await shownRow("Q-1"));
    await waitFor(() => expect(window.location.hash).toBe("#/q/Q-1"));
    expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-1", back: { kind: "questions" } });
    expect(await screen.findByRole("heading", { level: 2, name: "Are we using ML-DSA-44 for voting keys?" })).toBeInTheDocument();
    // A link to one question opens it, and Back goes to the list that was showing.
    act(() => {
      window.location.hash = "#/q/Q-4";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-4", back: { kind: "questions" } }));
    await user.click(screen.getByRole("button", { name: "Questions" }));
    await waitFor(() => expect(window.location.hash).toBe("#/questions"));
  });

  it("should follow the hash to the Roadmap and to one epic, and write it when one opens", async () => {
    const user = userEvent.setup();
    const { app } = await web();
    act(() => {
      window.location.hash = "#/roadmap";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "roadmap" }));
    const link = within(screen.getByRole("navigation", { name: "Decisions" })).getByRole("link", { name: "Roadmap" });
    expect(link).toHaveAttribute("aria-current", "page");
    // The web page lists the roadmap the service holds: its categories, and the epics in each.
    const roadmap = await screen.findByRole("region", { name: "Roadmap" });
    await waitFor(() => expect(within(roadmap).getByRole("heading", { name: /^PQAI/ })).toBeInTheDocument());
    expect(within(roadmap).getByRole("heading", { name: /^No category/ })).toBeInTheDocument();
    await user.click(await shownRow("R-5"));
    await waitFor(() => expect(window.location.hash).toBe("#/r/R-5"));
    expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-5", back: { kind: "roadmap" } });
    expect(await screen.findByRole("heading", { level: 2, name: "Segwit" })).toBeInTheDocument();
    // A link to one epic opens it, and Back goes to the list that was showing.
    act(() => {
      window.location.hash = "#/r/R-1";
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    await waitFor(() => expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-1", back: { kind: "roadmap" } }));
    await user.click(within(await screen.findByRole("article", { name: "Epic R-1" })).getByRole("button", { name: "Roadmap" }));
    await waitFor(() => expect(window.location.hash).toBe("#/roadmap"));
  });

  it("should ask a question from the web page without anything that acts in T3 Code", async () => {
    const user = userEvent.setup();
    const { decisions } = await web();
    act(() => decisions.getState().setDialog({ kind: "askQuestion" }));
    const form = await screen.findByRole("dialog", { name: "Ask a question" });
    // No switch to have an agent prepare it, and no threads to tell: both are the desktop app's.
    expect(within(form).queryByRole("switch")).toBeNull();
    expect(within(form).queryByRole("group", { name: /^Threads to tell/ })).toBeNull();
    expect(within(form).getByRole("group", { name: /^Answers to pick from/ })).toBeInTheDocument();
    await user.click(within(form).getByRole("button", { name: "Cancel" }));
  });

  it("should offer people, devices and Slack nudges in its settings, without the app's own parts", async () => {
    const user = userEvent.setup();
    await web();
    await user.click(screen.getByRole("button", { name: "Settings" }));
    const dialog = await screen.findByRole("dialog", { name: "Decisions settings" });
    expect(within(dialog).getByRole("region", { name: "Your devices" })).toBeInTheDocument();
    expect(within(dialog).getByRole("region", { name: "People who may sign in" })).toBeInTheDocument();
    // Slack nudges are the team service's, so the page offers them too.
    expect(within(dialog).getByRole("region", { name: "Slack nudges" })).toBeInTheDocument();
    expect(within(dialog).queryByRole("switch", { name: /This computer carries out decisions/ })).toBeNull();
    expect(within(dialog).queryByLabelText("Address")).toBeNull();
  });
});
