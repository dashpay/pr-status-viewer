import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { DecisionsError } from "../api";
import { createMockDecisionsApi } from "../mock/mockApi";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsDialogs } from "./DecisionsDialogs";

async function openForm(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<DecisionsDialogs />, options);
  rendered.decisions.getState().setDialog({ kind: "new" });
  const form = await screen.findByRole("dialog", { name: "New decision" });
  return { ...rendered, form, user: userEvent.setup() };
}

/** Fills the form with a decision that passes every check. */
async function fill(user: ReturnType<typeof userEvent.setup>, form: HTMLElement) {
  const f = within(form);
  await user.type(f.getByRole("textbox", { name: "Question" }), "Should the release notes list every renamed call?");
  await user.type(f.getByRole("textbox", { name: "Why it matters" }), "Callers read them to update.");
  const titles = f.getAllByRole("textbox", { name: "Title" });
  const means = f.getAllByRole("textbox", { name: "What it means" });
  const next = f.getAllByRole("textbox", { name: "What happens next if it is chosen" });
  const words = [
    ["List them all", "Every renamed call gets a line.", "A longer page."],
    ["Link the diff", "One link to the change.", "A short page."],
  ];
  for (let i = 0; i < 2; i++) {
    await user.type(titles[i], words[i][0]);
    await user.type(means[i], words[i][1]);
    await user.type(next[i], words[i][2]);
  }
}

describe("the new-decision form", () => {
  it("should show each problem the backend returns next to its field", async () => {
    const { user, form } = await openForm();
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "Question" }), "Which host");
    await user.click(f.getByRole("button", { name: "File the decision" }));
    const question = f.getByRole("textbox", { name: "Question" });
    await waitFor(() => expect(question).toHaveAttribute("aria-invalid", "true"));
    expect(question).toHaveAccessibleDescription("The question must end in a question mark.");
    expect(f.getByRole("textbox", { name: "Why it matters" })).toHaveAccessibleDescription('"Why it matters" is empty.');
    const titles = f.getAllByRole("textbox", { name: "Title" });
    expect(titles[0]).toHaveAccessibleDescription("The option's title is empty.");
    expect(titles[1]).toHaveAccessibleDescription("The option's title is empty.");
    expect(f.getAllByRole("textbox", { name: "What it means" })[1]).toHaveAccessibleDescription('"What it means" is empty.');
    expect(f.getByRole("alert")).toHaveTextContent(/things need fixing; each is marked above\./);
  });

  it("should list problems that name no field of the form above the buttons", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    api.file = async () => {
      throw new DecisionsError({
        code: "invalid_input",
        message: "linkedDecisions[0]: A decision cannot be linked to itself.",
        problems: [{ field: "linkedDecisions[0]", message: "A decision cannot be linked to itself." }],
      });
    };
    const { user, form } = await openForm({ api });
    await fill(user, form);
    await user.click(within(form).getByRole("button", { name: "File the decision" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent("A decision cannot be linked to itself.");
  });

  it("should file a team decision with the viewer as decider and open it", async () => {
    const { user, form, app, decisions } = await openForm();
    expect(within(form).getByRole("textbox", { name: "Decider" })).toHaveValue("QuantumExplorer");
    await fill(user, form);
    await user.selectOptions(within(form).getByRole("combobox", { name: "Importance" }), "critical");
    await user.click(within(form).getByRole("button", { name: "File the decision" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const screenNow = app.getState().decisionScreen;
    expect(screenNow).toMatchObject({ kind: "decision", id: expect.stringMatching(/^D-\d+$/) });
    const id = (screenNow as { id: string }).id;
    const view = decisions.getState().views[id];
    expect(view.decision.visibility).toBe("team");
    expect(view.decision.options.map((o) => o.title)).toEqual(["List them all", "Link the diff"]);
    // The decider's own importance, set right after filing.
    expect(view.level).toBe("critical");
  });

  it("should keep a decision only on this Mac when asked, on a desktop", async () => {
    const { user, form, app } = await openForm();
    await fill(user, form);
    await user.click(within(form).getByRole("radio", { name: /Only on this Mac/ }));
    await user.click(within(form).getByRole("button", { name: "File the decision" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(app.getState().decisionScreen).toMatchObject({ id: expect.stringMatching(/^L-\d+$/) });
  });

  it("should file a restricted decision when asked, numbered with the team's", async () => {
    const { user, form, app } = await openForm();
    await fill(user, form);
    expect(within(form).getByRole("radio", { name: /The whole team/ })).toBeChecked();
    await user.click(within(form).getByRole("radio", { name: /^Restricted/ }));
    await user.click(within(form).getByRole("button", { name: "File the decision" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(app.getState().decisionScreen).toMatchObject({ id: expect.stringMatching(/^S-\d+$/) });
  });

  it("should not offer Only on this Mac on a phone", async () => {
    const phone = await openForm({ appInfo: PHONE });
    expect(within(phone.form).queryByRole("radio", { name: /Only on this Mac/ })).toBeNull();
  });

  it("should not offer Only on this Mac on the web page", async () => {
    const web = await openForm({ mock: { mode: "web" } });
    expect(within(web.form).queryByRole("radio", { name: /Only on this Mac/ })).toBeNull();
  });

  it("should let only the decider set the importance", async () => {
    const { user, form } = await openForm();
    const decider = within(form).getByRole("textbox", { name: "Decider" });
    await user.clear(decider);
    await user.type(decider, "lklimek");
    expect(within(form).getByRole("combobox", { name: "Importance" })).toBeDisabled();
    expect(within(form).getByText("Only the decider can set it")).toBeInTheDocument();
  });

  it("should add options and links", async () => {
    const { user, form } = await openForm();
    const f = within(form);
    await user.click(f.getByRole("button", { name: "Add an option" }));
    expect(f.getByRole("region", { name: "Option C" })).toBeInTheDocument();
    await user.click(f.getByRole("button", { name: "Remove option C" }));
    expect(f.queryByRole("region", { name: "Option C" })).toBeNull();

    await user.type(f.getByRole("textbox", { name: "Pull request" }), "nonsense");
    await user.click(f.getByRole("button", { name: "Add link" }));
    expect(f.getByText("Use owner/name#123 or a github.com link.")).toBeInTheDocument();
    await user.clear(f.getByRole("textbox", { name: "Pull request" }));
    await user.type(f.getByRole("textbox", { name: "Pull request" }), "https://github.com/dashpay/platform/pull/6022");
    await user.click(f.getByRole("button", { name: "Add link" }));
    expect(f.getByText("Blocks Pull request dashpay/platform#6022")).toBeInTheDocument();
  });
});
