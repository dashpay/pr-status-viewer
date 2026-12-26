import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { EpicView } from "../types";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { epicChanges } from "./EpicDialogs";

async function open(dialog: "newEpic" | "category", options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<DecisionsDialogs />, options);
  rendered.decisions.getState().setDialog({ kind: dialog });
  const form = await screen.findByRole("dialog");
  return { ...rendered, form, user: userEvent.setup() };
}

describe("the new-epic form", () => {
  it("should make an epic by hand with its title, summary, category, project and GitHub issue, and open it", async () => {
    const { user, form, api, app } = await open("newEpic");
    expect(form).toHaveAccessibleName("New epic");
    expect(form).toHaveTextContent("Its tasks stay on GitHub.");
    await user.type(within(form).getByLabelText("Title"), "  Voting keys ");
    await user.type(within(form).getByLabelText(/^Summary/), "Keys that only vote.");
    // The categories are the register's own.
    await waitFor(() => expect(within(form).getByRole("option", { name: "PQAI" })).toBeInTheDocument());
    expect(within(within(form).getByLabelText("Category")).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "No category",
      "Core platform",
      "PQAI",
      "Wallets",
    ]);
    await user.selectOptions(within(form).getByLabelText("Category"), "PQAI");
    await user.type(within(form).getByLabelText(/^Project/), "dashpay/platform");
    await user.type(within(form).getByLabelText(/^GitHub issue/), "https://github.com/dashpay/platform/issues/7060");
    await user.click(within(form).getByRole("button", { name: "Make the epic" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const made = (await api.epic("R-9")).epic;
    expect(made).toMatchObject({
      title: "Voting keys",
      summary: "Keys that only vote.",
      category: "pqai",
      project: "dashpay/platform",
      anchor: { repo: "dashpay/platform", number: 7060 },
      madeBy: { kind: "person", login: "QuantumExplorer" },
      state: { state: "open" },
    });
    expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-9", back: { kind: "roadmap" } });
  });

  it("should make an epic with a title alone", async () => {
    const { user, form, api } = await open("newEpic");
    await user.type(within(form).getByLabelText("Title"), "Light clients");
    await user.click(within(form).getByRole("button", { name: "Make the epic" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect((await api.epic("R-9")).epic).toMatchObject({ title: "Light clients", summary: null, category: null, project: null, anchor: null });
    // No area checked: none is set, and the backend guesses one from the project.
    expect((await api.epic("R-9")).epic.areas).toEqual([]);
  });

  it("should make an epic in the areas checked, and hold them", async () => {
    const { user, form, api } = await open("newEpic");
    await user.type(within(form).getByLabelText("Title"), "Wallet keys");
    const areas = within(form).getByRole("group", { name: "Areas" });
    expect(within(areas).getAllByRole("checkbox").map((box) => box.parentElement?.textContent)).toEqual(["Mobile", "Platform", "Core"]);
    expect(areas).toHaveTextContent("Leave all unchecked to guess the area from the epic's project.");
    await user.click(within(areas).getByRole("checkbox", { name: "Core" }));
    await user.click(within(areas).getByRole("checkbox", { name: "Mobile" }));
    await user.click(within(form).getByRole("button", { name: "Make the epic" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const made = await api.epic("R-9");
    expect(made.epic.areas).toEqual(["mobile", "core"]);
    expect(made.epic.held.areas).toBe(true);
    expect(made.areasGuessed).toBe(false);
  });

  it("should show each problem the register returns next to the field it names, and send the same key again", async () => {
    const { user, form, api } = await open("newEpic");
    const create = vi.spyOn(api, "createEpic");
    // An empty title, and a GitHub issue another epic already has.
    await user.type(within(form).getByLabelText(/^GitHub issue/), "dashpay/platform#7005");
    await user.click(within(form).getByRole("button", { name: "Make the epic" }));
    await waitFor(() => expect(within(form).getByLabelText("Title")).toHaveAttribute("aria-invalid", "true"));
    expect(form).toHaveTextContent("The title is empty.");
    expect(within(form).getByLabelText(/^GitHub issue/)).toHaveAttribute("aria-invalid", "true");
    expect(form).toHaveTextContent("Epic R-1 is already the GitHub issue dashpay/platform#7005.");
    // Fixed, it goes through with the key the first try carried.
    await user.type(within(form).getByLabelText("Title"), "Voting keys");
    await user.clear(within(form).getByLabelText(/^GitHub issue/));
    await user.click(within(form).getByRole("button", { name: "Make the epic" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(create).toHaveBeenCalledTimes(2);
    expect(create.mock.calls[0][0].key).toBe(create.mock.calls[1][0].key);
  });

  it("should say what is wrong with a project or an issue as it is typed, before anything is sent", async () => {
    const { user, form, api } = await open("newEpic");
    const create = vi.spyOn(api, "createEpic");
    await user.type(within(form).getByLabelText("Title"), "Voting keys");
    await user.type(within(form).getByLabelText(/^Project/), "platform");
    await user.type(within(form).getByLabelText(/^GitHub issue/), "7005");
    await user.click(within(form).getByRole("button", { name: "Make the epic" }));
    expect(form).toHaveTextContent("Write the project as owner/name.");
    expect(form).toHaveTextContent("Use owner/name#123 or the issue's github.com link.");
    expect(create).not.toHaveBeenCalled();
  });

  it("should open as a sheet on a phone with the same fields", async () => {
    const { form, app } = await open("newEpic", { appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    for (const label of ["Title", /^Summary/, "Category", /^Project/, /^GitHub issue/]) expect(within(form).getByLabelText(label)).toBeInTheDocument();
  });
});

describe("the category form", () => {
  it("should make a category whose short name comes from its title", async () => {
    const { user, form, api } = await open("category");
    expect(form).toHaveAccessibleName("New category");
    await user.type(within(form).getByLabelText("Title"), "Developer tools");
    expect(form).toHaveTextContent("Its short name is developer-tools.");
    await user.type(within(form).getByLabelText(/^Summary/), "What the team builds with.");
    await user.click(within(form).getByRole("button", { name: "Make the category" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const made = (await api.roadmap({})).categories.find((c) => c.category.name === "developer-tools")?.category;
    expect(made).toMatchObject({ title: "Developer tools", summary: "What the team builds with.", madeBy: { kind: "person", login: "QuantumExplorer" } });
  });

  it("should refuse a title with nothing to make a name from, and show the register's problem for one that is too long", async () => {
    const { user, form, api } = await open("category");
    const put = vi.spyOn(api, "putCategory");
    await user.type(within(form).getByLabelText("Title"), "***");
    await user.click(within(form).getByRole("button", { name: "Make the category" }));
    expect(form).toHaveTextContent("Give the category a title with letters or digits in it.");
    expect(put).not.toHaveBeenCalled();
    await user.clear(within(form).getByLabelText("Title"));
    await user.type(within(form).getByLabelText("Title"), "t".repeat(101));
    await user.click(within(form).getByRole("button", { name: "Make the category" }));
    await waitFor(() => expect(form).toHaveTextContent("The category's title is 101 characters long; the most is 100."));
    expect(within(form).getByLabelText("Title")).toHaveAttribute("aria-invalid", "true");
  });
});

describe("the changes an edit sends", () => {
  const view = {
    epic: {
      id: "R-1",
      title: "Segwit",
      summary: null,
      category: "pqai",
      project: "dashpay/platform",
      anchor: { repo: "dashpay/platform", number: 7005 },
      state: { state: "open" },
    },
  } as unknown as EpicView;
  const draft = { title: "Segwit", summary: "", category: "pqai", project: "dashpay/platform", issue: "dashpay/platform#7005", release: "" };
  const anchor = { repo: "dashpay/platform", number: 7005 };

  it("should send nothing when nothing changed, whatever the case of a repository's name", () => {
    expect(epicChanges(view, draft, "open", "dashpay/platform", anchor)).toEqual([]);
    expect(epicChanges(view, draft, "open", "DashPay/Platform", { repo: "DashPay/Platform", number: 7005 })).toEqual([]);
  });

  it("should send each field that differs, and only those", () => {
    expect(epicChanges(view, { ...draft, title: " Segregated witness " }, "open", "dashpay/platform", anchor)).toEqual([
      { field: "title", value: "Segregated witness" },
    ]);
    expect(epicChanges(view, { ...draft, summary: " Smaller signatures. ", category: "" }, "done", null, null)).toEqual([
      { field: "summary", value: "Smaller signatures." },
      { field: "category", value: null },
      { field: "project", value: null },
      { field: "anchor", value: null },
      { field: "state", value: "done" },
    ]);
  });

  it("should send the version when it was set, changed or emptied, and not when it only differs by spaces around it", () => {
    expect(epicChanges(view, { ...draft, release: " Platform v5.2.0 " }, "open", "dashpay/platform", anchor)).toEqual([{ field: "release", value: "Platform v5.2.0" }]);
    const planned = { ...view, epic: { ...view.epic, release: "Platform v5.2.0" } } as EpicView;
    expect(epicChanges(planned, { ...draft, release: "Platform v5.2.0 " }, "open", "dashpay/platform", anchor)).toEqual([]);
    expect(epicChanges(planned, { ...draft, release: "Core v24" }, "open", "dashpay/platform", anchor)).toEqual([{ field: "release", value: "Core v24" }]);
    // Emptied: none is set, and the version is guessed from the milestone again.
    expect(epicChanges(planned, draft, "open", "dashpay/platform", anchor)).toEqual([{ field: "release", value: null }]);
  });
});
