// The Decisions area inside the app as App.tsx composes it: the "Decision"
// tag on pull request rows and cards, "Needs me" of the pull request views,
// the sidebar group, the palette, ⌘4, and the phone's tab.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import App from "../../App";
import { createMockApi } from "../../mock/mockApi";
import { mockSnapshot } from "../../mock/snapshot";
import { createAppStore, StoreProvider } from "../../state/store";
import { viewCounts } from "../../lib/select";
import { Shell } from "../../components/shell/Shell";
import { PrTable } from "../../components/table/PrTable";
import { DESKTOP, PHONE, renderDecisions } from "../testUtils";
import { DECIDE_STEP } from "../lib/prLinks";

/** The list row of this id, once it is on screen. It waits: a row that is not there yet is tried again. */
function shownRow(id: string): Promise<HTMLElement> {
  return waitFor(() => {
    const row = document.querySelector<HTMLElement>(`[data-dl-row='${id}']`);
    if (!row) throw new Error(`The row ${id} is not on screen.`);
    return row;
  });
}


const sidebar = () => screen.getByRole("complementary", { name: "Views and projects" });
const decisionsNav = () => screen.getByRole("navigation", { name: "Decisions" });
const prRow = (id: string) => document.querySelector<HTMLElement>(`[data-pr-row="${id}"]`)!;

describe("the app with decisions", () => {
  it("should tag a pull request an open decision blocks, and open the decision from the tag", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    await waitFor(() => expect(within(prRow("dashpay/platform#6022")).getByRole("button", { name: /^Decision: D-12/ })).toBeInTheDocument());
    const mine = within(prRow("dashpay/platform#6022")).getByRole("button", { name: /^Decision: D-12/ });
    expect(mine).toHaveAccessibleName(/yours to take/);
    expect(mine).toHaveClass("mine");
    // Someone else's decision is tagged too, without making it the viewer's move.
    const theirs = within(prRow("dashpay/platform#5750")).getByRole("button", { name: /^Decision: D-22/ });
    expect(theirs).not.toHaveClass("mine");
    expect(within(prRow("dashpay/platform#6033")).queryByRole("button", { name: /^Decision/ })).toBeNull();

    await user.click(mine);
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-12", back: { kind: "needsMe" } });
    expect(app.getState().expandedId).toBeNull();
    expect(await screen.findByRole("heading", { level: 2, name: "Should the SDK's fetch call be renamed before 5.2?" })).toBeInTheDocument();
  });

  it("should count a pull request that waits on the viewer's decision under Needs me, with the next step to decide", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    const plain = viewCounts(mockSnapshot()).needsMe;
    await waitFor(() => expect(viewCounts(app.getState().snapshot).needsMe).toBeGreaterThan(plain));
    const pullRequestViews = within(sidebar()).getByRole("navigation", { name: "Views" });
    expect(within(pullRequestViews).getByRole("button", { name: /^Needs me/ })).toHaveTextContent(String(viewCounts(app.getState().snapshot).needsMe));
    await user.click(within(pullRequestViews).getByRole("button", { name: /^Needs me/ }));
    const row = prRow("dashpay/platform#6034");
    expect(row).toBeInTheDocument();
    expect(row).toHaveTextContent(DECIDE_STEP);
  });

  it("should change nothing about the pull request lists without decisions", async () => {
    const store = createAppStore(createMockApi({ latencyMs: 0, appInfo: DESKTOP }));
    render(
      <StoreProvider store={store}>
        <Shell>
          <PrTable />
        </Shell>
      </StoreProvider>,
    );
    await act(async () => {
      await store.getState().init();
    });
    expect(viewCounts(store.getState().snapshot).needsMe).toBe(viewCounts(mockSnapshot()).needsMe);
    expect(screen.queryByRole("button", { name: /^Decision/ })).toBeNull();
    expect(screen.queryByRole("navigation", { name: "Decisions" })).toBeNull();
    expect(prRow("dashpay/platform#6034")).not.toHaveTextContent(DECIDE_STEP);
  });

  it("should add a Decisions group to the sidebar that opens the area and leaves it again", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    const nav = within(decisionsNav());
    await waitFor(() => expect(nav.getByRole("button", { name: /^Needs me/ })).toHaveTextContent("8"));
    expect(nav.getByRole("button", { name: /^Inbox/ })).toHaveAccessibleName("Inbox 3 drafts");
    expect(nav.getByRole("button", { name: "Goals" })).toBeInTheDocument();
    await user.click(nav.getByRole("button", { name: "Team log" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "log" });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Team log");
    expect(screen.getByRole("main", { name: "Decisions" })).toBeInTheDocument();
    expect(nav.getByRole("button", { name: "Team log" })).toHaveAttribute("aria-current", "page");
    // No pull request view is current while the area shows.
    expect(within(within(sidebar()).getByRole("navigation", { name: "Views" })).queryAllByRole("button", { current: "page" })).toEqual([]);
    await user.click(within(within(sidebar()).getByRole("navigation", { name: "Views" })).getByRole("button", { name: /^Mine/ }));
    expect(app.getState().decisionScreen).toBeNull();
    expect(screen.getByRole("main", { name: "Pull requests" })).toBeInTheDocument();
  });

  it("should list Expectations after Needs me in the sidebar, with how many need the viewer, and open one from there", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    const nav = within(decisionsNav());
    await waitFor(() => expect(nav.getByRole("button", { name: /^Expectations/ })).toHaveAccessibleName("Expectations 3 need you"));
    expect(nav.getAllByRole("button").map((b) => b.querySelector(".nav-label")?.textContent).filter(Boolean)).toEqual([
      "Needs me",
      "Expectations",
      "Questions",
      "Roadmap",
      "Meetings",
      "Goals",
      "Team log",
      "Inbox",
      "Only on this Mac",
    ]);
    await user.click(nav.getByRole("button", { name: /^Expectations/ }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectations" });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Expectations");
    expect(nav.getByRole("button", { name: /^Expectations/ })).toHaveAttribute("aria-current", "page");
    // The screens load when first shown.
    await user.click(await shownRow("E-1"));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-1", back: { kind: "expectations" } });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Expectation E-1");
    expect(await screen.findByRole("heading", { level: 2, name: "Post-quantum identity registration is complete on iOS." })).toBeInTheDocument();
    // The list it came from stays the current one.
    expect(nav.getByRole("button", { name: /^Expectations/ })).toHaveAttribute("aria-current", "page");
    // Back on the page returns to it.
    await user.click(within(screen.getByRole("article", { name: "Expectation E-1" })).getByRole("button", { name: "Expectations" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectations" });
  });

  it("should list Questions after Expectations in the sidebar, with how many wait on the viewer, and open one from there", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    const nav = within(decisionsNav());
    await waitFor(() => expect(nav.getByRole("button", { name: /^Questions/ })).toHaveAccessibleName("Questions 2 wait on you"));
    await user.click(nav.getByRole("button", { name: /^Questions/ }));
    expect(app.getState().decisionScreen).toEqual({ kind: "questions" });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Questions");
    expect(nav.getByRole("button", { name: /^Questions/ })).toHaveAttribute("aria-current", "page");
    // The screens load when first shown.
    await user.click(await shownRow("Q-1"));
    expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-1", back: { kind: "questions" } });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Question Q-1");
    expect(await screen.findByRole("heading", { level: 2, name: "Are we using ML-DSA-44 for voting keys?" })).toBeInTheDocument();
    // The list it came from stays the current one, and Back on the page returns to it.
    expect(nav.getByRole("button", { name: /^Questions/ })).toHaveAttribute("aria-current", "page");
    await user.click(within(screen.getByRole("article", { name: "Question Q-1" })).getByRole("button", { name: "Questions" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "questions" });
    // "Ask the grader" on a decision's page is another thing, and is still there.
    await user.click(nav.getByRole("button", { name: /^Needs me/ }));
    await user.click(await shownRow("D-12"));
    expect(await screen.findByRole("heading", { name: /Ask the grader/ })).toBeInTheDocument();
  });

  it("should open New decision and Settings from the sidebar", async () => {
    const user = userEvent.setup();
    await renderDecisions(<App />);
    await user.click(within(decisionsNav()).getByRole("button", { name: "+ New decision" }));
    // The dialogs load when first opened.
    expect(await screen.findByRole("dialog", { name: "New decision" })).toBeInTheDocument();
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Cancel" }));
    await user.click(within(decisionsNav()).getByRole("button", { name: "Settings…" }));
    expect(await screen.findByRole("dialog", { name: "Decisions settings" })).toBeInTheDocument();
  });

  it("should offer the area in the command palette", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    await waitFor(() => expect(within(decisionsNav()).getByRole("button", { name: /^Needs me/ })).toHaveTextContent("8"));
    act(() => app.getState().setPaletteOpen(true));
    const labels = screen.getAllByRole("option").map((o) => o.textContent ?? "");
    for (const label of [
      "Go to Decisions: Needs me",
      "Go to Decisions: Expectations",
      "Go to Decisions: Questions",
      "Go to Decisions: Roadmap",
      "Go to Decisions: Meetings",
      "Go to Decisions: Goals",
      "Go to Decisions: Team log",
      "Go to Decisions: Inbox (3)",
      "New decision…",
      "New expectation…",
      "Ask a question…",
      "New epic…",
      "Bring in a meeting…",
      "Decisions settings…",
    ]) {
      expect(labels.some((l) => l.startsWith(label)), label).toBe(true);
    }
    await user.type(screen.getByRole("combobox"), "decide the top");
    await user.keyboard("{Enter}");
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-14", back: { kind: "needsMe" } });
    // A pull request view from the palette leaves the area, even the one already chosen.
    act(() => app.getState().setPaletteOpen(true));
    await user.type(screen.getByRole("combobox"), "go to mine");
    await user.keyboard("{Enter}");
    expect(app.getState().decisionScreen).toBeNull();
  });

  it("should open the new-expectation form from the palette", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    await waitFor(() => expect(within(decisionsNav()).getByRole("button", { name: /^Needs me/ })).toHaveTextContent("8"));
    act(() => app.getState().setPaletteOpen(true));
    await user.type(screen.getByRole("combobox"), "new expectation");
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("dialog", { name: "New expectation" })).toBeInTheDocument();
  });

  it("should go to the Questions list and open the ask form from the palette", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    await waitFor(() => expect(within(decisionsNav()).getByRole("button", { name: /^Needs me/ })).toHaveTextContent("8"));
    act(() => app.getState().setPaletteOpen(true));
    await user.type(screen.getByRole("combobox"), "decisions: questions");
    await user.keyboard("{Enter}");
    expect(app.getState().decisionScreen).toEqual({ kind: "questions" });
    act(() => app.getState().setPaletteOpen(true));
    await user.type(screen.getByRole("combobox"), "ask a question");
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("dialog", { name: "Ask a question" })).toBeInTheDocument();
  });

  it("should list the Roadmap after Questions in the sidebar, open it and an epic, and go there and make an epic from the palette", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />);
    const nav = within(decisionsNav());
    await waitFor(() => expect(nav.getByRole("button", { name: /^Needs me/ })).toHaveTextContent("8"));
    await user.click(nav.getByRole("button", { name: "Roadmap" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "roadmap" });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Roadmap");
    expect(nav.getByRole("button", { name: "Roadmap" })).toHaveAttribute("aria-current", "page");
    // The screens load when first shown.
    await user.click(await shownRow("R-1"));
    expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-1", back: { kind: "roadmap" } });
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Epic R-1");
    expect(nav.getByRole("button", { name: "Roadmap" })).toHaveAttribute("aria-current", "page");
    // Back goes to the Roadmap.
    await user.click(within(await screen.findByRole("article", { name: "Epic R-1" })).getByRole("button", { name: "Roadmap" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "roadmap" });

    act(() => app.getState().setDecisionScreen({ kind: "needsMe" }));
    act(() => app.getState().setPaletteOpen(true));
    await user.type(screen.getByRole("combobox"), "decisions: roadmap");
    await user.keyboard("{Enter}");
    expect(app.getState().decisionScreen).toEqual({ kind: "roadmap" });
    act(() => app.getState().setPaletteOpen(true));
    // The Roadmap's area drop-down is a combobox too: the palette's is the one to type in.
    await user.type(screen.getByRole("combobox", { name: "Search pull requests and commands" }), "new epic");
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("dialog", { name: "New epic" })).toBeInTheDocument();
  });

  it("should go to Needs me with Ctrl 4", async () => {
    const { app } = await renderDecisions(<App />);
    fireEvent.keyDown(document.body, { key: "4", ctrlKey: true, bubbles: true });
    expect(app.getState().decisionScreen).toEqual({ kind: "needsMe" });
  });

  it("should add a Decisions tab on a phone, and keep the desktop's T3 Code parts off it", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<App />, { appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    const tabs = within(screen.getByRole("navigation", { name: "Views" }));
    const tab = tabs.getByRole("button", { name: /^Decisions/ });
    await user.click(tab);
    expect(app.getState().decisionScreen).toEqual({ kind: "needsMe" });
    expect(tab).toHaveAttribute("aria-current", "page");
    expect(tabs.getByRole("button", { name: /^Mine/ })).not.toHaveAttribute("aria-current");
    await user.click(tabs.getByRole("button", { name: /^Mine/ }));
    expect(app.getState().decisionScreen).toBeNull();
  });
});
