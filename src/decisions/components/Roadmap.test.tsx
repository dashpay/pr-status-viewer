import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ROADMAP_AREA_KEY, ROADMAP_NEEDS_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { Roadmap } from "./Roadmap";

const row = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row="${id}"]`)!;
/** The whole line of an epic: the part that opens it, and its GitHub issue beside it. */
const line = (id: string) => row(id).parentElement as HTMLElement;
/** The sections shown, top to bottom, each with the ids of its rows. */
const sections = () =>
  screen
    .getAllByRole("region")
    .filter((r) => r.classList.contains("rm-cat"))
    .map((r) => [
      within(r).getByRole("heading").textContent?.replace(/\s+/g, " ").trim(),
      Array.from(r.querySelectorAll<HTMLElement>("[data-dl-row]")).map((x) => x.dataset.dlRow),
    ]);
const section = (name: RegExp) => screen.getByRole("region", { name });

async function open(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <Roadmap />
      <DecisionsDialogs />
    </>,
    options,
  );
  await waitFor(() => expect(rendered.decisions.getState().roadmap.loaded).toBe(true));
  return { ...rendered, user: userEvent.setup() };
}

describe("the Roadmap", () => {
  it("should show one section per category in the order of their titles, then the epics in none", async () => {
    await open();
    expect(sections()).toEqual([
      ["Core platform 3 epics", ["R-3", "R-2", "R-7"]],
      ["PQAI 2 epics", ["R-1", "R-5"]],
      ["Wallets 1 epic", ["R-6"]],
      ["No category 1 epic", ["R-8"]],
    ]);
    expect(screen.getByText("7 epics open")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Closed" })).toHaveAttribute("aria-pressed", "false");
    // A category shows its summary under its heading.
    expect(section(/^PQAI/)).toHaveTextContent("Post-quantum cryptography and what the AI agents build.");
  });

  it("should give each row its id, its title, where it stands in words, its project and what belongs to it", async () => {
    await open();
    const keys = row("R-1");
    expect(within(keys).getByText("R-1")).toBeInTheDocument();
    expect(within(keys).getByText("Epic: post-quantum identity keys")).toBeInTheDocument();
    // The state is a word on a pill, never a colour alone.
    expect(within(keys).getByText("Open")).toHaveClass("pill");
    expect(keys).toHaveTextContent("dashpay/platform");
    expect(keys).toHaveTextContent("2 issues, 2 pull requests");
    // An epic with nothing joined says nothing of it.
    expect(row("R-8")).not.toHaveTextContent("issue");
  });

  it("should give each row its areas and how many of its items are done", async () => {
    await open();
    expect(row("R-1")).toHaveTextContent("Mobile, Platform");
    expect(row("R-1")).toHaveTextContent("2 of 5 done");
    // Guessed from its project, and nothing joined: no count.
    expect(row("R-8")).toHaveTextContent("Platform");
    expect(row("R-8")).not.toHaveTextContent("done");
  });

  it("should show each category's areas and how far it has got, counting the epics the list leaves out", async () => {
    await open();
    expect(section(/^PQAI/).querySelector(".rm-cat__progress")).toHaveTextContent("Mobile, Platform · 0 of 2 epics done · 3 of 8 items done");
    // The done epic of Wallets is counted while only the open one is listed.
    expect(section(/^Wallets/).querySelector(".rm-cat__progress")).toHaveTextContent("Mobile, Platform, Core · 1 of 2 epics done · 0 of 3 items done");
    expect(section(/^No category/).querySelector(".rm-cat__progress")).toHaveTextContent("Platform · 0 of 1 epic done");
  });

  it("should show only the epics of the area chosen, leave out a category with none, and remember the choice", async () => {
    localStorage.removeItem(ROADMAP_AREA_KEY);
    try {
      const { user, api } = await open();
      const area = screen.getByRole("combobox", { name: "Area" });
      expect(area).toHaveValue("");
      expect(within(area).getAllByRole("option").map((o) => o.textContent)).toEqual(["All areas", "Mobile", "Platform", "Core"]);
      await user.selectOptions(area, "Mobile");
      await waitFor(() =>
        expect(sections()).toEqual([
          ["PQAI 1 epic", ["R-1"]],
          ["Wallets 1 epic", ["R-6"]],
        ]),
      );
      // The rollup counts only the epics in the area.
      expect(section(/^PQAI/).querySelector(".rm-cat__progress")).toHaveTextContent("0 of 1 epic done");
      expect(localStorage.getItem(ROADMAP_AREA_KEY)).toBe("mobile");
      // The backend filters: the area travels in the query.
      expect((await api.roadmap({ show: "open", area: "mobile" })).categories).toHaveLength(2);

      // Opened again, it shows the same area.
      cleanup();
      await open();
      expect(screen.getByRole("combobox", { name: "Area" })).toHaveValue("mobile");
      expect(sections().map(([name]) => name)).toEqual(["PQAI 1 epic", "Wallets 1 epic"]);

      // Core: only a done epic, so its category is listed and says it has no open one.
      await userEvent.setup().selectOptions(screen.getByRole("combobox", { name: "Area" }), "Core");
      await waitFor(() => expect(sections()).toEqual([["Wallets 0 epics", []]]));
      expect(section(/^Wallets/)).toHaveTextContent("No open epic in this category.");

      await userEvent.setup().selectOptions(screen.getByRole("combobox", { name: "Area" }), "All areas");
      await waitFor(() => expect(sections()).toHaveLength(4));
      expect(localStorage.getItem(ROADMAP_AREA_KEY)).toBeNull();
    } finally {
      localStorage.removeItem(ROADMAP_AREA_KEY);
    }
  });

  it("should say what is in an epic's way in plain words, with how many are late or at risk, and nothing when nothing is", async () => {
    await open();
    expect(row("R-1")).toHaveTextContent("2 decisions, 1 question, 1 expectation in its way");
    expect(row("R-1")).toHaveTextContent("1 late or at risk");
    expect(row("R-2")).toHaveTextContent("1 decision in its way");
    expect(row("R-2")).not.toHaveTextContent("late or at risk");
    expect(row("R-6")).toHaveTextContent("1 question, 1 expectation in its way");
    for (const id of ["R-5", "R-7", "R-8"]) expect(row(id)).not.toHaveTextContent("in its way");
  });

  it("should link an epic's GitHub issue, with its milestone and sub-issue progress, or that it is closed there", async () => {
    await open();
    const issue = within(line("R-1")).getByRole("link", { name: "GitHub issue dashpay/platform#7005" });
    expect(issue).toHaveAttribute("href", "https://github.com/dashpay/platform/issues/7005");
    expect(line("R-1")).toHaveTextContent("Milestone v5.2 · 3 of 8 sub-issues done");
    // Closed on GitHub, and still open here because a person said so.
    expect(line("R-3")).toHaveTextContent("Closed on GitHub · 6 of 6 sub-issues done");
    expect(within(row("R-3")).getByText("Open")).toBeInTheDocument();
    expect(line("R-8")).toHaveTextContent("0 of 3 sub-issues done");
    // An epic with no GitHub issue has no link.
    expect(within(line("R-5")).queryByRole("link")).toBeNull();
    expect(within(line("R-6")).queryByRole("link")).toBeNull();
    // The link is not inside the button that opens the epic.
    expect(row("R-1").contains(issue)).toBe(false);
  });

  it("should tag an epic the automatic grouping made, and one that came from GitHub, and not one a person made", async () => {
    await open();
    expect(within(row("R-5")).getByText("Grouped automatically")).toBeInTheDocument();
    expect(within(row("R-1")).getByText("From GitHub")).toBeInTheDocument();
    expect(within(row("R-6")).queryByText("Grouped automatically")).toBeNull();
    expect(within(row("R-6")).queryByText("From GitHub")).toBeNull();
  });

  it("should switch to the closed epics and back, and say when a category has none", async () => {
    const { user, decisions } = await open();
    await user.click(screen.getByRole("button", { name: "Closed" }));
    await waitFor(() => expect(decisions.getState().roadmap).toMatchObject({ show: "closed", loading: false }));
    expect(sections()).toEqual([
      ["Core platform 0 epics", []],
      ["PQAI 0 epics", []],
      ["Wallets 1 epic", ["R-4"]],
    ]);
    expect(within(row("R-4")).getByText("Done")).toHaveClass("pill");
    expect(section(/^PQAI/)).toHaveTextContent("No epic in this category is done or dropped.");
    expect(screen.getByText("1 epic closed")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Open" }));
    await waitFor(() => expect(row("R-1")).not.toBeNull());
  });

  it("should fold a category away and bring it back", async () => {
    const { user } = await open();
    const toggle = within(section(/^PQAI/)).getByRole("button", { name: /^PQAI/ });
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(row("R-1")).toBeNull();
    await user.click(toggle);
    expect(row("R-1")).not.toBeNull();
  });

  it("should open an epic, with the Roadmap to come back to", async () => {
    const { user, app } = await open();
    await user.click(row("R-5"));
    expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-5", back: { kind: "roadmap" } });
  });

  it("should offer New epic and New category in the bar", async () => {
    const { user, decisions } = await open();
    await user.click(screen.getByRole("button", { name: "New epic" }));
    expect(await screen.findByRole("dialog", { name: "New epic" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await user.click(screen.getByRole("button", { name: "New category" }));
    expect(decisions.getState().dialog).toEqual({ kind: "category" });
    expect(await screen.findByRole("dialog", { name: "New category" })).toBeInTheDocument();
  });

  it("should edit a category from its heading", async () => {
    const { user } = await open();
    await user.click(screen.getByRole("button", { name: "Edit the category PQAI" }));
    const form = await screen.findByRole("dialog", { name: "Edit the category PQAI" });
    const title = within(form).getByLabelText("Title");
    expect(title).toHaveValue("PQAI");
    expect(form).toHaveTextContent("Its short name is pqai.");
    await user.clear(title);
    await user.type(title, "Post-quantum and AI");
    await user.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // The section keeps its epics under the new title.
    await waitFor(() => expect(sections()[1]).toEqual(["Post-quantum and AI 2 epics", ["R-1", "R-5"]]));
  });

  it("should remove a category after asking, and leave its epics in none", async () => {
    const { user } = await open();
    await user.click(screen.getByRole("button", { name: "Remove the category PQAI" }));
    const confirm = await screen.findByRole("dialog", { name: "Remove the category PQAI?" });
    expect(confirm).toHaveTextContent("Its epics stay on the roadmap, in no category. Nothing changes on GitHub.");
    // Cancel changes nothing.
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(sections()).toHaveLength(4);
    await user.click(screen.getByRole("button", { name: "Remove the category PQAI" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove category" }));
    await waitFor(() =>
      expect(sections()).toEqual([
        ["Core platform 3 epics", ["R-3", "R-2", "R-7"]],
        ["Wallets 1 epic", ["R-6"]],
        ["No category 3 epics", ["R-8", "R-1", "R-5"]],
      ]),
    );
    // "No category" is no category: it cannot be edited or removed.
    expect(within(section(/^No category/)).queryByRole("button", { name: /^Edit|^Remove/ })).toBeNull();
  });

  it("should read the roadmap again when the roadmap changes", async () => {
    const { api } = await open();
    // Someone else drops an epic, and an app reports a new epic issue.
    await act(async () => {
      const segwit = await api.epic("R-5");
      await api.updateEpic("R-5", { version: segwit.epic.version, changes: [{ field: "state", value: "dropped" }] });
      await (await api.roadmapMock()).reportEpicIssues([
        { repo: "dashpay/platform", number: 7040, title: "Epic: light clients", open: true, milestone: null, subIssues: null, url: "https://github.com/dashpay/platform/issues/7040", observedAt: new Date().toISOString() },
      ]);
    });
    await waitFor(() => expect(sections()[1]).toEqual(["PQAI 1 epic", ["R-1"]]));
    await waitFor(() => expect(sections()[3]).toEqual(["No category 2 epics", ["R-8", "R-9"]]));
    expect(within(row("R-9")).getByText("From GitHub")).toBeInTheDocument();
  });

  it("should read it again when a decision, a question or an expectation changes, because what is in an epic's way comes from them", async () => {
    const { api } = await open();
    expect(row("R-6")).toHaveTextContent("1 question, 1 expectation in its way");
    // The viewer answers Q-1 somewhere else: it is out of the backups epic's way.
    await act(async () => {
      await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
    });
    await waitFor(() => expect(row("R-6")).toHaveTextContent("1 expectation in its way"));
    expect(row("R-6")).not.toHaveTextContent("question");
    // The expectation is withdrawn by whoever expected it.
    await act(async () => {
      api.simulateExpectationMove("E-4");
    });
    await waitFor(() => expect(row("R-6")).toBeInTheDocument());
    // A decision in the keys epic's way is withdrawn.
    await act(async () => {
      const d12 = await api.read("D-12");
      await api.withdraw("D-12", { expectedVersion: d12.decision.version, reason: null });
    });
    await waitFor(() => expect(row("R-1")).toHaveTextContent("1 decision, 1 question, 1 expectation in its way"));
  });

  it("should say in one plain line that the roadmap needs the team's service, not in a dialog", async () => {
    await open({ mock: { state: "unreachable" } });
    expect(screen.getByRole("status")).toHaveTextContent(ROADMAP_NEEDS_SERVICE);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.querySelector("[data-dl-row]")).toBeNull();
    // There is nothing to add to without it.
    expect(screen.queryByRole("button", { name: "New epic" })).toBeNull();
    expect(screen.queryByRole("button", { name: "New category" })).toBeNull();
  });

  it("should say the same when the app is signed out of the service", async () => {
    await open({ mock: { state: "signedOut" } });
    expect(screen.getByRole("status")).toHaveTextContent(ROADMAP_NEEDS_SERVICE);
  });

  it("should say so calmly when the roadmap has no epic", async () => {
    await open({ mock: { state: "empty" } });
    expect(screen.getByRole("status")).toHaveTextContent("The roadmap has no epic yet.");
    expect(screen.getByRole("button", { name: "New epic" })).toBeInTheDocument();
  });

  // ---- The automatic grouping ----

  const grouping = () => screen.getByRole("group", { name: "Automatic grouping" });
  const groupNow = () => within(grouping()).getByRole("button", { name: "Group now" });
  const bothSwitchesOn = async (api: Awaited<ReturnType<typeof open>>["api"], decisions: Awaited<ReturnType<typeof open>>["decisions"]) => {
    await act(async () => {
      await decisions.getState().setRunner({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: true, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    });
    expect(await api.runnerSettings()).toMatchObject({ enabled: true, groupRoadmap: true });
  };

  it("should say in one line what the automatic grouping last did, with its notes and counts behind Details", async () => {
    const { user } = await open();
    expect(grouping()).toHaveTextContent("Grouped automatically 4 d ago by lklimek: 1 epic made, 3 items joined, 2 left alone, 0 skipped");
    const details = grouping().querySelector("details")!;
    expect(details.open).toBe(false);
    await user.click(within(grouping()).getByText("Details"));
    expect(details.open).toBe(true);
    expect(details).toHaveTextContent("Three items about Segwit made one new epic. The flaky test and the contributing guide fit no epic.");
    expect(details).toHaveTextContent("5 candidates were given to the thread.");
    expect(details).toHaveTextContent("3 issues or pull requests were left out because someone outside the project wrote them.");
    expect(details).toHaveTextContent("0 more were left out because there were too many.");
    expect(details).toHaveTextContent("Ran on lklimek's Mac Studio, started by itself.");
    expect(details).toHaveTextContent("To undo a wrong grouping, take the item out of its epic or edit the epic.");
    // Nothing was skipped, so no reason is listed.
    expect(details).not.toHaveTextContent("Skipped, and why");
  });

  it("should keep the line about the grouping when an epic on the screen changes", async () => {
    const { decisions } = await open();
    // An epic is edited from its own page: the store swaps it into the roadmap it already holds.
    await act(async () => {
      await decisions.getState().updateEpic("R-8", 1, [{ field: "title", value: "Contract migrations" }]);
    });
    await waitFor(() => expect(row("R-8")).toHaveTextContent("Contract migrations"));
    expect(decisions.getState().roadmap.view?.lastGrouping?.id).toBe("g_1");
    expect(grouping()).toHaveTextContent("Grouped automatically 4 d ago by lklimek");
  });

  it("should show the notes of a run as plain text, never as markup", async () => {
    const { user, decisions, api } = await open();
    await bothSwitchesOn(api, decisions);
    await user.click(groupNow());
    await waitFor(() => expect(grouping()).toHaveTextContent("Grouping now…"));
    const notes = '<img src=x onerror="alert(1)"> [a link](https://example.org) <b>bold</b>';
    await act(async () => {
      await (await api.roadmapMock()).finishGrouping({ newCategories: [], newEpics: [], joins: [], categoriesSet: [], areasSet: [], leftAlone: 9, notes });
    });
    await waitFor(() => expect(grouping()).toHaveTextContent("0 epics made, 0 items joined, 9 left alone, 0 skipped"));
    const shown = grouping().querySelector(".rm-grouping__notes")!;
    expect(shown.textContent).toBe(notes);
    // No element was made of it.
    expect(shown.children).toHaveLength(0);
    expect(grouping().querySelector("img, a, b")).toBeNull();
  });

  it("should offer Group now in the desktop app, disabled with the reason until both switches are on", async () => {
    const { decisions, api } = await open();
    await waitFor(() => expect(decisions.getState().runner).not.toBeNull());
    expect(groupNow()).toBeDisabled();
    expect(groupNow()).toHaveAccessibleDescription("Turn on “This computer carries out decisions” in the Decisions settings to group the roadmap here.");
    await act(async () => {
      await decisions.getState().setRunner({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    });
    expect(groupNow()).toBeDisabled();
    expect(groupNow()).toHaveAccessibleDescription("Turn on “Group the roadmap on this computer” in the Decisions settings to group the roadmap here.");
    await bothSwitchesOn(api, decisions);
    // The last run is four days old: a person may ask.
    expect(groupNow()).toBeEnabled();
    expect(groupNow()).not.toHaveAccessibleDescription();
  });

  it("should start a run from Group now, say that it runs, and show what it did when it ends", async () => {
    const { user, decisions, api } = await open();
    await bothSwitchesOn(api, decisions);
    await user.click(groupNow());
    await waitFor(() => expect(grouping()).toHaveTextContent("Grouping now… Started just now by you."));
    expect(groupNow()).toBeDisabled();
    expect(groupNow()).toHaveAccessibleDescription("A grouping is running now. Wait for it to end.");
    expect(within(grouping()).queryByRole("alert")).toBeNull();
    // Nothing of the roadmap changed yet.
    expect(sections().map((s) => s[0])).toEqual(["Core platform 3 epics", "PQAI 2 epics", "Wallets 1 epic", "No category 1 epic"]);

    // The thread hands its report in: the screen reads itself again.
    await act(async () => {
      await (await api.roadmapMock()).finishGrouping();
    });
    await waitFor(() => expect(grouping()).toHaveTextContent("Grouped automatically just now by you: 1 epic made, 7 items joined, 2 left alone, 0 skipped"));
    expect(sections()).toContainEqual(["PQAI 3 epics", ["R-1", "R-9", "R-5"]]);
    expect(row("R-9")).toHaveTextContent("Identity key rotation");
    expect(within(row("R-9")).getByText("Grouped automatically")).toBeInTheDocument();
    expect(row("R-9")).toHaveTextContent("2 issues, 1 pull request");
    // A person may ask again once it is an hour old.
    expect(groupNow()).toBeDisabled();
    expect(groupNow()).toHaveAccessibleDescription("The last grouping started less than an hour ago. You can ask again in 60 minutes.");
  });

  it("should list why something was skipped, with its count", async () => {
    const { user, decisions, api } = await open();
    await bothSwitchesOn(api, decisions);
    await user.click(groupNow());
    await waitFor(() => expect(grouping()).toHaveTextContent("Grouping now…"));
    // While the thread works, the viewer puts one of the candidates in another epic by hand.
    await act(async () => {
      const keys = await api.epic("R-1");
      await api.joinEpic("R-1", { version: keys.epic.version, item: { kind: "issue", repo: "dashpay/platform", number: 7170 } });
      await (await api.roadmapMock()).finishGrouping();
    });
    await waitFor(() => expect(grouping()).toHaveTextContent("1 epic made, 6 items joined, 2 left alone, 1 skipped"));
    await user.click(within(grouping()).getByText("Details"));
    const details = grouping().querySelector("details")!;
    expect(details).toHaveTextContent("Skipped, and why");
    expect(within(details).getByText("It is in another epic already: 1")).toBeInTheDocument();
    // It stayed where the viewer put it.
    expect((await api.epic("R-1")).epic.items.map((j) => j.by.kind)).toContain("person");
    expect((await api.epic("R-6")).epic.items.some((j) => j.item.kind === "issue" && j.item.number === 7170)).toBe(false);
  });

  it("should say in plain words that the last grouping failed, and change nothing", async () => {
    const { user, decisions, api } = await open();
    await bothSwitchesOn(api, decisions);
    await user.click(groupNow());
    await waitFor(() => expect(grouping()).toHaveTextContent("Grouping now…"));
    await act(async () => {
      await (await api.roadmapMock()).failGrouping("The grouping thread failed or was stopped.");
    });
    await waitFor(() => expect(grouping()).toHaveTextContent("The last grouping failed: The grouping thread failed or was stopped."));
    expect(sections().map((s) => s[0])).toEqual(["Core platform 3 epics", "PQAI 2 epics", "Wallets 1 epic", "No category 1 epic"]);
  });

  it("should say why Group now was refused when the backend refuses it", async () => {
    const { user, decisions, api } = await open();
    await bothSwitchesOn(api, decisions);
    // The switch is turned off behind the screen's back: the backend's own sentence is shown.
    await api.setRunnerSettings({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    await user.click(groupNow());
    expect(await within(grouping()).findByRole("alert")).toHaveTextContent(
      "Turn on \"Group the roadmap on this computer\" in the Decisions settings to group the roadmap here.",
    );
    expect(grouping()).toHaveTextContent("Grouped automatically 4 d ago by lklimek");
  });

  it("should tag a category the automatic grouping made, and not one a person made", async () => {
    const { user, decisions, api } = await open();
    await bothSwitchesOn(api, decisions);
    await user.click(groupNow());
    await waitFor(() => expect(grouping()).toHaveTextContent("Grouping now…"));
    await act(async () => {
      await (await api.roadmapMock()).finishGrouping({
        newCategories: [{ name: "identity", title: "Identity", summary: "Who a person is on the platform." }],
        newEpics: [
          { key: "rotation", title: "Identity key rotation", summary: "", category: "identity", project: "dashpay/platform" },
          { key: "backups", title: "Backup files", summary: "", category: "identity", project: "" },
        ],
        joins: [
          { epic: "rotation", item: "dashpay/platform#7200" },
          { epic: "rotation", item: "dashpay/platform#7201" },
          { epic: "rotation", item: "dashpay/platform#6170" },
        ],
        categoriesSet: [],
        areasSet: [],
        leftAlone: 6,
        notes: "",
      });
    });
    await waitFor(() => expect(grouping()).toHaveTextContent("1 category made, 2 epics made, 3 items joined, 6 left alone, 0 skipped"));
    const identity = section(/^Identity/);
    expect(within(identity).getAllByText("Grouped automatically")[0]).toHaveClass("rm-cat__source");
    expect(identity.querySelector(".rm-cat__source")).toHaveAttribute("title", expect.stringContaining("The automatic grouping made this category."));
    // A category a person made has no such tag on its heading.
    expect(section(/^Wallets/).querySelector(".rm-cat__source")).toBeNull();
    expect(section(/^PQAI/).querySelector(".rm-cat__source")).toBeNull();
    // It can be edited and removed like any other.
    expect(within(identity).getByRole("button", { name: "Edit the category Identity" })).toBeInTheDocument();
  });

  it("should show what was grouped on a phone and on the web page, and offer Group now on neither", async () => {
    const phone = await open({ appInfo: PHONE });
    await waitFor(() => expect(phone.app.getState().appInfo.platform).toBe("phone"));
    expect(grouping()).toHaveTextContent("Grouped automatically 4 d ago by lklimek");
    expect(within(grouping()).queryByRole("button", { name: "Group now" })).toBeNull();
    cleanup();

    await open({ mock: { mode: "web" } });
    expect(grouping()).toHaveTextContent("Grouped automatically 4 d ago by lklimek");
    expect(within(grouping()).queryByRole("button", { name: "Group now" })).toBeNull();
  });

  it("should say that nothing was grouped yet where it can be started, and nothing at all where it cannot", async () => {
    const desktop = await open({ mock: { state: "empty" } });
    expect(grouping()).toHaveTextContent("The roadmap has not been grouped automatically yet.");
    expect(grouping().querySelector("details")).toBeNull();
    expect(groupNow()).toBeDisabled();
    expect(desktop.decisions.getState().roadmap.view?.lastGrouping).toBeNull();
    cleanup();
    await open({ mock: { state: "empty", mode: "web" } });
    expect(screen.queryByRole("group", { name: "Automatic grouping" })).toBeNull();
  });

  it("should list the same sections and rows in the phone layout", async () => {
    const { app } = await open({ appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    expect(sections().map((s) => s[0])).toEqual(["Core platform 3 epics", "PQAI 2 epics", "Wallets 1 epic", "No category 1 epic"]);
    expect(row("R-1")).toHaveTextContent("2 decisions, 1 question, 1 expectation in its way");
    expect(within(line("R-1")).getByRole("link", { name: "GitHub issue dashpay/platform#7005" })).toBeInTheDocument();
  });
});
