import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { MOCK_LEAD, MOCK_SECOND, MOCK_THIRD } from "../mock/expectations";
import { ROADMAP } from "../nav";
import { EPIC_CHANGED_NOTICE, ROADMAP_NEEDS_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";
import { DecisionsDialogs } from "./DecisionsDialogs";

async function open(id: string, options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <DecisionsArea />
      <DecisionsDialogs />
    </>,
    { screen: { kind: "epic", id, back: ROADMAP }, ...options },
  );
  if (!options.mock?.state) await screen.findByRole("heading", { level: 2 });
  return { ...rendered, user: userEvent.setup() };
}

const fact = (name: string) => screen.getByText(name, { selector: "dt" }).nextElementSibling as HTMLElement;
const region = (name: string) => screen.getByRole("region", { name });
/** The ids of the rows shown in "In its way", top to bottom. */
const inTheWay = () => Array.from(region("In its way").querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow);
/** What belongs to it: each group's heading with its items' references. */
const belongs = () =>
  within(region("What belongs to it"))
    .getAllByRole("group")
    .map((g) => [g.getAttribute("aria-label"), within(g).getAllByRole("listitem").map((li) => li.querySelector(".mono")?.textContent)]);
const item = (reference: string) =>
  within(region("What belongs to it"))
    .getAllByRole("listitem")
    .find((li) => li.querySelector(".mono")?.textContent === reference)!;

describe("the epic page", () => {
  it("should show the title, where it stands, the category, the project, the summary and who made it", async () => {
    await open("R-1");
    const page = screen.getByRole("article", { name: "Epic R-1" });
    expect(screen.getByRole("heading", { level: 2, name: "Epic: post-quantum identity keys" })).toBeInTheDocument();
    // The epic's own pill; what belongs to it says where each stands in words too.
    expect(within(page).getAllByText("Open").find((el) => el.classList.contains("pill"))).toBeDefined();
    expect(within(page).getAllByText("From GitHub")[0]).toBeInTheDocument();
    expect(screen.getByText("Identity keys that stay safe against a quantum computer, from the protocol to the wallets.")).toBeInTheDocument();
    // The category by its title, not its short name.
    await waitFor(() => expect(fact("Category")).toHaveTextContent("PQAI"));
    expect(fact("Project")).toHaveTextContent("dashpay/platform");
    expect(fact("Made by")).toHaveTextContent("the import from GitHub");
    // The areas a person set, and how far it has got.
    expect(fact("Areas")).toHaveTextContent("Mobile, Platform");
    expect(fact("Areas")).not.toHaveTextContent("guessed");
    expect(fact("Progress")).toHaveTextContent("2 of 5 done");
  });

  it("should say an epic's area is guessed from its project when nobody set one", async () => {
    await open("R-2");
    expect(fact("Areas")).toHaveTextContent("Platform (guessed from its project)");
  });

  it("should show each issue and pull request with its title and where it stands, a done one with its day", async () => {
    await open("R-1");
    const merged = item("dashpay/platform#6101");
    expect(merged).toHaveTextContent("feat(identity): hybrid signer for identity keys");
    expect(merged.querySelector(".rm-item__state")?.textContent).toMatch(/^Done \S/);
    expect(item("dashpay/platform#7102").querySelector(".rm-item__state")).toHaveTextContent(/^Open$/);
    // Not reported by any app yet: said so, and with no title.
    expect(item("dashpay/platform#6034").querySelector(".rm-item__state")).toHaveTextContent(/^Not read yet$/);
    expect(item("dashpay/platform#6034").querySelector(".rm-item__title")).toBeNull();
    // A decision's state is the register's own.
    expect(item("D-15").querySelector(".rm-item__state")).toHaveTextContent(/^Open$/);
  });

  it("should link the GitHub issue and say what was last seen of it there", async () => {
    await open("R-1");
    const issue = screen.getByRole("link", { name: "dashpay/platform#7005" });
    expect(issue).toHaveAttribute("href", "https://github.com/dashpay/platform/issues/7005");
    const line = issue.closest("p")!;
    expect(line).toHaveTextContent("GitHub issue");
    expect(line).toHaveTextContent("Open on GitHub · Milestone v5.2 · 3 of 8 sub-issues done");
    expect(line).toHaveTextContent("last seen");
  });

  it("should say that an epic is closed on GitHub while it stays open here, and show none for an epic without an issue", async () => {
    await open("R-3");
    expect(screen.getByRole("link", { name: "dashpay/platform#7016" }).closest("p")).toHaveTextContent("Closed on GitHub · 6 of 6 sub-issues done");
    expect(within(screen.getByRole("article", { name: "Epic R-3" })).getByText("Open")).toHaveClass("pill");
  });

  it("should tag an epic the automatic grouping made, and say who made one a person made", async () => {
    await open("R-5");
    expect(screen.getByText("Grouped automatically")).toBeInTheDocument();
    expect(fact("Made by")).toHaveTextContent("the automatic grouping");
    expect(screen.queryByText("GitHub issue")).toBeNull();
  });

  it("should list what is in its way as the rows of the decisions, the question and the expectation, each opening its page", async () => {
    const { user, app } = await open("R-1");
    await waitFor(() => expect(inTheWay()).toEqual(["D-12", "D-15", "Q-5", "E-1"]));
    const way = region("In its way");
    // Each is the row its own list shows.
    await waitFor(() => expect(within(way).getByText("Should the SDK's fetch call be renamed before 5.2?")).toBeInTheDocument());
    await waitFor(() => expect(within(way).getByText("Will the iOS build move to Xcode 17 before the 5.2 release?")).toBeInTheDocument());
    await waitFor(() => expect(within(way).getByText("Post-quantum identity registration is complete on iOS.")).toBeInTheDocument());
    // The expectation says how it stands, in words.
    expect(within(way).getByText("At risk")).toBeInTheDocument();
    await user.click(way.querySelector<HTMLElement>("[data-dl-row='D-15']")!);
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-15", back: { kind: "roadmap" } });
  });

  it("should open a question and an expectation that are in its way", async () => {
    const { user, app } = await open("R-6");
    await waitFor(() => expect(inTheWay()).toEqual(["Q-1", "E-4"]));
    await user.click(region("In its way").querySelector<HTMLElement>("[data-dl-row='Q-1']")!);
    expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-1", back: { kind: "roadmap" } });
    act(() => app.getState().setDecisionScreen({ kind: "epic", id: "R-6", back: ROADMAP }));
    await waitFor(() => expect(inTheWay()).toEqual(["Q-1", "E-4"]));
    await user.click(region("In its way").querySelector<HTMLElement>("[data-dl-row='E-4']")!);
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-4", back: { kind: "roadmap" } });
  });

  it("should say why it slipped: the level in words, where it slipped first with who waited on whom, who waits now, and what happened", async () => {
    const { user, app } = await open("R-1");
    const why = await screen.findByRole("region", { name: "Why it slipped" });
    expect(within(why).getByText("At risk")).toHaveClass("pill");
    expect(why).toHaveTextContent("Something it depends on is in trouble. It slipped first at E-3");
    // The review three levels down first, then the decision its explanation named.
    const causes = () => Array.from(why.querySelectorAll<HTMLElement>("[data-ws-cause]")).map((c) => c.dataset.wsCause);
    expect(causes()).toEqual(["E-3", "D-15"]);
    const review = why.querySelector<HTMLElement>("[data-ws-cause='E-3']")!;
    expect(review).toHaveTextContent("The signer change is reviewed.");
    expect(review).toHaveTextContent(`You waited on the mobile team (${MOCK_LEAD}), who waited on ${MOCK_SECOND}, who waited on ${MOCK_THIRD}.`);
    expect(within(review).getByText("Late")).toHaveClass("pill");
    expect(why.querySelector("[data-ws-cause='D-15']")).toHaveTextContent("Named as a cause on E-3.");
    // Who waits on whom now, and what happened, oldest first.
    const waits = within(within(why).getByRole("group", { name: "Who waits on whom" })).getAllByRole("listitem");
    expect(waits.map((w) => w.dataset.wsWait)).toEqual(expect.arrayContaining(["D-15", "Q-5"]));
    const happened = Array.from(why.querySelectorAll<HTMLElement>("[data-ws-event]")).map((e) => e.dataset.wsEvent);
    expect(happened).toEqual(["dateMoved", "datePassed", "explained"]);
    const moved = why.querySelector<HTMLElement>("[data-ws-event='dateMoved']")!;
    expect(moved).toHaveTextContent(new RegExp(`Date moved from .+, 2 days later, before it was agreed\\. ${MOCK_LEAD} offered it and you accepted\\.`));
    expect(moved).toHaveTextContent("“The signer lands two days later than that.”");
    // Each id opens its page.
    await user.click(within(review).getByRole("button", { name: "E-3" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-3", back: { kind: "roadmap" } });
  });

  it("should say in words that an epic with nothing dated tied to it has no dates", async () => {
    await open("R-5");
    const why = await screen.findByRole("region", { name: "Why it slipped" });
    expect(within(why).getByText("No dates")).toHaveClass("pill");
    expect(why).toHaveTextContent("No expectation with a date is tied to it.");
    expect(why.querySelectorAll("[data-ws-cause], [data-ws-event]")).toHaveLength(0);
  });

  it("should say that nothing is in its way when nothing is", async () => {
    await open("R-5");
    expect(region("In its way")).toHaveTextContent("Nothing is in its way.");
    expect(inTheWay()).toEqual([]);
  });

  it("should list what belongs to it by kind, with who joined each", async () => {
    await open("R-1");
    expect(belongs()).toEqual([
      ["Issues", ["dashpay/platform#7101", "dashpay/platform#7102"]],
      ["Pull requests", ["dashpay/platform#6101", "dashpay/platform#6034"]],
      ["Decisions", ["D-15"]],
    ]);
    expect(item("dashpay/platform#7101")).toHaveTextContent("Joined automatically");
    expect(item("dashpay/platform#6034")).toHaveTextContent("Joined by you");
    expect(item("D-15")).toHaveTextContent("Joined by you");
  });

  it("should open an issue or a pull request on GitHub and show only its reference, and open a decision's page", async () => {
    const { user, app } = await open("R-1");
    const issue = within(item("dashpay/platform#7101")).getByRole("link", { name: "dashpay/platform#7101" });
    expect(issue).toHaveAttribute("href", "https://github.com/dashpay/platform/issues/7101");
    expect(within(item("dashpay/platform#6101")).getByRole("link")).toHaveAttribute("href", "https://github.com/dashpay/platform/pull/6101");
    // Tasks stay on GitHub: nothing of the issue is copied here, only where it is.
    expect(item("dashpay/platform#7101").textContent).toMatch(/^dashpay\/platform#7101 Identity keys: key type registry Done \S.* Joined automatically Take out$/);
    await user.click(within(item("D-15")).getByRole("button", { name: "D-15" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-15", back: { kind: "roadmap" } });
  });

  it("should list a question and an expectation that belong to it, each opening its page", async () => {
    const { user, app } = await open("R-6");
    expect(belongs()).toEqual([
      ["Issues", ["dashpay/platform#7150"]],
      ["Questions", ["Q-1"]],
      ["Expectations", ["E-4"]],
    ]);
    await user.click(within(item("E-4")).getByRole("button", { name: "E-4" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-4", back: { kind: "roadmap" } });
  });

  it("should take an item out, and remember it in the register", async () => {
    const { user, api } = await open("R-5");
    await user.click(screen.getByRole("button", { name: "Take out issue dashpay/platform#7130" }));
    await waitFor(() => expect(belongs()[0]).toEqual(["Issues", ["dashpay/platform#7131"]]));
    expect((await api.epic("R-5")).epic.leftOut).toEqual([{ kind: "issue", repo: "dashpay/platform", number: 7130 }]);
  });

  it("should add an issue, a pull request by its link, and a decision, a question and an expectation by their ids", async () => {
    const { user } = await open("R-5");
    const add = region("Add something");
    const field = within(add).getByLabelText("What to add");
    const submit = within(add).getByRole("button", { name: "Add" });
    expect(submit).toBeDisabled();
    for (const typed of ["dashpay/platform#7200", "https://github.com/dashpay/platform/pull/6200", "d-14", "Q-4", "E-2"]) {
      await user.type(field, typed);
      await user.click(submit);
      await waitFor(() => expect(field).toHaveValue(""));
    }
    await waitFor(() =>
      expect(belongs()).toEqual([
        ["Issues", ["dashpay/platform#7130", "dashpay/platform#7131", "dashpay/platform#7200"]],
        ["Pull requests", ["dashpay/platform#6140", "dashpay/platform#6200"]],
        ["Decisions", ["D-14"]],
        ["Questions", ["Q-4"]],
        ["Expectations", ["E-2"]],
      ]),
    );
    expect(item("dashpay/platform#7200")).toHaveTextContent("Joined by you");
    // What was added and is open is in its way now.
    await waitFor(() => expect(inTheWay()).toEqual(["D-14", "Q-4", "E-2"]));
  });

  it("should take a short reference as a pull request when the person says so", async () => {
    const { user } = await open("R-5");
    const add = region("Add something");
    await user.selectOptions(within(add).getByLabelText("What owner/name#123 names"), "Pull request");
    await user.type(within(add).getByLabelText("What to add"), "dashpay/platform#6300");
    await user.click(within(add).getByRole("button", { name: "Add" }));
    await waitFor(() => expect(belongs()[1]).toEqual(["Pull requests", ["dashpay/platform#6140", "dashpay/platform#6300"]]));
  });

  it("should say what is wrong with what was typed, and what the register refuses, next to the field", async () => {
    const { user } = await open("R-5");
    const add = region("Add something");
    const field = within(add).getByLabelText("What to add");
    await user.type(field, "the keys epic");
    await user.click(within(add).getByRole("button", { name: "Add" }));
    expect(within(add).getByRole("alert")).toHaveTextContent("Use owner/name#123, a github.com link, or an id such as D-12, Q-3 or E-7.");
    expect(field).toHaveAttribute("aria-invalid", "true");
    await user.clear(field);
    await user.type(field, "D-999");
    await user.click(within(add).getByRole("button", { name: "Add" }));
    await waitFor(() => expect(within(add).getByRole("alert")).toHaveTextContent("There is no decision D-999."));
    await user.clear(field);
    await user.type(field, "L-3");
    await user.click(within(add).getByRole("button", { name: "Add" }));
    await waitFor(() => expect(within(add).getByRole("alert")).toHaveTextContent("L-3 is a local decision, kept on one computer."));
    // Nothing of it offers a move: these are not in another epic.
    expect(within(add).queryByRole("button", { name: "Move it here" })).toBeNull();
  });

  it("should offer to move an issue here when the register says it is in another epic", async () => {
    const { user, api } = await open("R-5");
    const add = region("Add something");
    await user.type(within(add).getByLabelText("What to add"), "dashpay/platform#7101");
    await user.click(within(add).getByRole("button", { name: "Add" }));
    await waitFor(() => expect(within(add).getByRole("alert")).toHaveTextContent("Issue dashpay/platform#7101 is already in epic R-1."));
    expect(belongs()[0][1]).not.toContain("dashpay/platform#7101");
    await user.click(within(add).getByRole("button", { name: "Move it here" }));
    await waitFor(() => expect(belongs()[0]).toEqual(["Issues", ["dashpay/platform#7130", "dashpay/platform#7131", "dashpay/platform#7101"]]));
    expect(within(add).queryByRole("alert")).toBeNull();
    // It left the other epic in the same step.
    expect((await api.epic("R-1")).epic.items.map((j) => j.item)).not.toContainEqual({ kind: "issue", repo: "dashpay/platform", number: 7101 });
  });

  it("should edit the title, the summary, the category, the project, the state and the GitHub issue, sending only what changed", async () => {
    const { user, api, decisions } = await open("R-8");
    await user.click(screen.getByRole("button", { name: "Edit" }));
    const form = await screen.findByRole("dialog", { name: "Edit R-8" });
    expect(within(form).getByLabelText("Title")).toHaveValue("Epic: contract migrations");
    expect(within(form).getByLabelText(/^GitHub issue/)).toHaveValue("dashpay/platform#7020");
    await user.clear(within(form).getByLabelText("Title"));
    await user.type(within(form).getByLabelText("Title"), "Contract migrations");
    await user.type(within(form).getByLabelText(/^Summary/), "Moving a contract to a new version.");
    await waitFor(() => expect(within(form).getByRole("option", { name: "PQAI" })).toBeInTheDocument());
    await user.selectOptions(within(form).getByLabelText("Category"), "PQAI");
    await user.selectOptions(within(form).getByLabelText("Where it stands"), "Dropped");
    await user.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const saved = (await api.epic("R-8")).epic;
    expect(saved).toMatchObject({
      title: "Contract migrations",
      summary: "Moving a contract to a new version.",
      category: "pqai",
      state: { state: "dropped" },
      // One call, one version.
      version: 2,
      // The project and the issue were not touched, so they were not sent.
      project: "dashpay/platform",
      anchor: { repo: "dashpay/platform", number: 7020 },
    });
    // What the viewer set by hand is held from now on.
    // The project and the issue were not sent, so they are not held.
    expect(saved.held).toEqual({ title: true, summary: true, category: true, state: true, project: false, anchor: false, areas: false, release: false });
    // The page shows it without a reload.
    expect(screen.getByRole("heading", { level: 2, name: "Contract migrations" })).toBeInTheDocument();
    expect(within(screen.getByRole("article", { name: "Epic R-8" })).getByText("Dropped", { selector: ".pill" })).toBeInTheDocument();
    expect(decisions.getState().epics["R-8"].epic.version).toBe(2);
  });

  it("should set the areas with checkboxes, hold them, and guess from the project again when all are unchecked", async () => {
    const { user, api } = await open("R-8");
    expect(fact("Areas")).toHaveTextContent("Platform (guessed from its project)");
    await user.click(screen.getByRole("button", { name: "Edit" }));
    let form = await screen.findByRole("dialog", { name: "Edit R-8" });
    const areas = within(form).getByRole("group", { name: "Areas" });
    expect(within(areas).getAllByRole("checkbox").map((box) => (box as HTMLInputElement).checked)).toEqual([false, false, false]);
    expect(areas).toHaveTextContent("Leave all unchecked to guess the area from the epic's project.");
    await user.click(within(areas).getByRole("checkbox", { name: "Core" }));
    await user.click(within(areas).getByRole("checkbox", { name: "Mobile" }));
    await user.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    let saved = (await api.epic("R-8")).epic;
    // In the listed order, held, and nothing else sent.
    expect(saved.areas).toEqual(["mobile", "core"]);
    expect(saved.held).toMatchObject({ areas: true, title: false });
    await waitFor(() => expect(fact("Areas")).toHaveTextContent("Mobile, Core"));
    expect(fact("Areas")).not.toHaveTextContent("guessed");

    await user.click(screen.getByRole("button", { name: "Edit" }));
    form = await screen.findByRole("dialog", { name: "Edit R-8" });
    for (const name of ["Mobile", "Core"]) await user.click(within(form).getByRole("checkbox", { name }));
    await user.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    saved = (await api.epic("R-8")).epic;
    expect(saved.areas).toEqual([]);
    expect(saved.held.areas).toBe(true);
    await waitFor(() => expect(fact("Areas")).toHaveTextContent("Platform (guessed from its project)"));
  });

  it("should close the edit form without a call when nothing changed, and show the register's problems next to their fields", async () => {
    const { user, api } = await open("R-8");
    await user.click(screen.getByRole("button", { name: "Edit" }));
    let form = await screen.findByRole("dialog", { name: "Edit R-8" });
    await user.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect((await api.epic("R-8")).epic.version).toBe(1);

    await user.click(screen.getByRole("button", { name: "Edit" }));
    form = await screen.findByRole("dialog", { name: "Edit R-8" });
    await user.clear(within(form).getByLabelText("Title"));
    // Another epic's GitHub issue.
    await user.clear(within(form).getByLabelText(/^GitHub issue/));
    await user.type(within(form).getByLabelText(/^GitHub issue/), "dashpay/platform#7005");
    await user.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(within(form).getByLabelText("Title")).toHaveAttribute("aria-invalid", "true"));
    expect(form).toHaveTextContent("The title is empty.");
    expect(form).toHaveTextContent("Epic R-1 is already the GitHub issue dashpay/platform#7005.");
    // What only the form can see: a pull request is no epic issue.
    await user.clear(within(form).getByLabelText(/^GitHub issue/));
    await user.type(within(form).getByLabelText(/^GitHub issue/), "https://github.com/dashpay/platform/pull/6101");
    await user.click(within(form).getByRole("button", { name: "Save" }));
    expect(form).toHaveTextContent("That is a pull request. An epic is a GitHub issue.");
    expect((await api.epic("R-8")).epic.version).toBe(1);
  });

  it("should say that the epic changed and show the latest when someone else changed it first", async () => {
    const { user, api } = await open("R-5");
    // Someone else changes it, and the change stream has not caught up.
    await act(async () => {
      (await api.roadmapMock()).simulateEpicEdit("R-5", false);
    });
    await user.click(screen.getByRole("button", { name: "Take out issue dashpay/platform#7130" }));
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(EPIC_CHANGED_NOTICE));
    // Nothing was taken out, and the page holds the version the register has now.
    expect(belongs()[0][1]).toContain("dashpay/platform#7130");
    await user.click(screen.getByRole("button", { name: "OK" }));
    expect(screen.queryByText(EPIC_CHANGED_NOTICE)).toBeNull();
    // The same press now works.
    await user.click(screen.getByRole("button", { name: "Take out issue dashpay/platform#7130" }));
    await waitFor(() => expect(belongs()[0][1]).not.toContain("dashpay/platform#7130"));
  });

  it("should read itself again when the roadmap changes, and when what is in its way does", async () => {
    const { api } = await open("R-6");
    await waitFor(() => expect(inTheWay()).toEqual(["Q-1", "E-4"]));
    await act(async () => {
      await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
    });
    await waitFor(() => expect(inTheWay()).toEqual(["E-4"]));
    await act(async () => {
      await (await api.roadmapMock()).joinAsMachine("R-6", { kind: "issue", repo: "dashpay/platform", number: 7151 });
    });
    await waitFor(() => expect(item("dashpay/platform#7151")).toHaveTextContent("Joined automatically"));
  });

  it("should go back to the Roadmap", async () => {
    const { user, app } = await open("R-5");
    await user.click(within(screen.getByRole("article", { name: "Epic R-5" })).getByRole("button", { name: "Roadmap" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "roadmap" });
  });

  it("should say in one plain line that the roadmap needs the team's service", async () => {
    await open("R-1", { mock: { state: "unreachable" } });
    await waitFor(() => expect(screen.getByRole("article", { name: "Epic R-1" })).toHaveTextContent(ROADMAP_NEEDS_SERVICE));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("region", { name: "Add something" })).toBeNull();
  });

  it("should say that there is no such epic", async () => {
    await renderDecisions(<DecisionsArea />, { screen: { kind: "epic", id: "R-99", back: ROADMAP } });
    await waitFor(() => expect(screen.getByRole("article", { name: "Epic R-99" })).toHaveTextContent("There is no epic R-99."));
  });

  it("should show the same page as a full screen on a phone", async () => {
    const { app } = await open("R-1", { appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    expect(screen.getByRole("heading", { level: 2, name: "Epic: post-quantum identity keys" })).toBeInTheDocument();
    await waitFor(() => expect(inTheWay()).toEqual(["D-12", "D-15", "Q-5", "E-1"]));
    // "Why it slipped" is a chunk of its own: wait for it.
    const why = await screen.findByRole("region", { name: "Why it slipped" });
    expect(why).toHaveTextContent("At risk");
    expect(why.querySelector("[data-ws-cause='E-3']")).toBeInTheDocument();
    expect(belongs().map((g) => g[0])).toEqual(["Issues", "Pull requests", "Decisions"]);
    expect(region("Add something")).toBeInTheDocument();
  });
});
