import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DecisionsError } from "../api";
import { createMockDecisionsApi } from "../mock/mockApi";
import { EXPECTATIONS_NEED_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { parseAbout } from "./NewExpectationDialog";

const DAY = 86_400_000;
const iso = (offset: number) => new Date(Date.now() + offset * DAY).toISOString().slice(0, 10);

async function openForm(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<DecisionsDialogs />, options);
  rendered.decisions.getState().setDialog({ kind: "newExpectation" });
  const form = await screen.findByRole("dialog", { name: "New expectation" });
  return { ...rendered, form, user: userEvent.setup() };
}

/** The "Of whom" list, once the people and the teams have arrived. */
async function ofWhom(form: HTMLElement) {
  const select = within(form).getByRole("combobox", { name: "Of whom" });
  await waitFor(() => expect(within(select).getAllByRole("option").length).toBeGreaterThan(1));
  return select;
}

/** Sets a date field, which a person fills with the date picker. */
async function setDate(user: ReturnType<typeof userEvent.setup>, field: HTMLElement, value: string) {
  await user.clear(field);
  await user.type(field, value);
}

describe("the new-expectation form", () => {
  it("should file one for a person from the people list and open it", async () => {
    const { user, form, api, app, decisions } = await openForm();
    const send = vi.spyOn(api, "fileExpectation");
    const f = within(form);
    // The people who may sign in, without the viewer, then the teams, each with whoever answers for it.
    const of = await ofWhom(form);
    expect(within(of).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Choose a person or a team",
      "lklimek",
      "shumkov",
      "octo-dev",
      "ana",
      "bruno",
      "petra",
      "the mobile team (lklimek)",
      "the platform-sdk team (shumkov)",
    ]);
    expect(within(of).getAllByRole("group").map((g) => g.getAttribute("label"))).toEqual(["People", "Teams"]);
    expect(of).toHaveAccessibleDescription("Something expected of a team goes to its lead, so it always waits on someone with a name.");

    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The wallet shows the new key type.");
    await user.selectOptions(of, "person:lklimek");
    await setDate(user, f.getByLabelText("By"), iso(5));
    await user.type(f.getByRole("textbox", { name: /^Why/ }), "Testers ask for it.");
    await user.type(f.getByRole("combobox", { name: /^Project/ }), "dashpay/platform");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    expect(send).toHaveBeenCalledTimes(1);
    const request = send.mock.calls[0][0];
    expect(request.key).toMatch(/^ui-/);
    expect(request.expectation).toEqual({
      what: "The wallet shows the new key type.",
      why: "Testers ask for it.",
      expectedOf: { kind: "person", login: "lklimek" },
      due: iso(5),
      parent: null,
      project: "dashpay/platform",
      about: [],
    });
    // It opens, with the Expectations list to go back to.
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-9", back: { kind: "expectations" } });
    expect(decisions.getState().expectations["E-9"]).toMatchObject({ waitsOn: "lklimek", standing: "unanswered" });
  });

  it("should file one of a team from the teams list", async () => {
    const { user, form, api, decisions } = await openForm();
    const send = vi.spyOn(api, "fileExpectation");
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The Android wallet uses the new signer.");
    await user.selectOptions(await ofWhom(form), "team:mobile");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send.mock.calls[0][0].expectation.expectedOf).toEqual({ kind: "team", team: "mobile" });
    // The store filled in who answers: the team's lead.
    expect(decisions.getState().expectations["E-9"].expectation.expectedOf).toEqual({ kind: "team", team: "mobile", answers: "lklimek" });
  });

  it("should show each problem the backend returns next to the field it names", async () => {
    const { user, form, app, api } = await openForm();
    const f = within(form);
    const of = await ofWhom(form);
    // Nothing is said about what is expected, the date has passed, and the
    // person chosen is taken off the list of people before it is filed.
    await user.selectOptions(of, "person:lklimek");
    await api.removePerson("lklimek");
    await setDate(user, f.getByLabelText("By"), iso(-2));
    await user.click(f.getByRole("button", { name: "File the expectation" }));

    const what = f.getByRole("textbox", { name: "What is expected" });
    await waitFor(() => expect(what).toHaveAttribute("aria-invalid", "true"));
    expect(what).toHaveAccessibleDescription("What is expected is empty.");
    expect(f.getByLabelText("By")).toHaveAttribute("aria-invalid", "true");
    expect(f.getByLabelText("By")).toHaveAccessibleDescription("The date has already passed.");
    expect(of).toHaveAttribute("aria-invalid", "true");
    expect(of).toHaveAccessibleDescription(/lklimek is not on the list of people who may sign in, so could never answer\.$/);
    expect(f.getByRole("alert")).toHaveTextContent("3 things need fixing; each is marked above.");
    // Nothing was filed, and the form stays open to be fixed.
    expect(app.getState().decisionScreen).toBeNull();

    await user.type(what, "The wallet shows the new key type.");
    await user.selectOptions(of, "person:shumkov");
    await setDate(user, f.getByLabelText("By"), iso(3));
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("should ask for who it is expected of before anything is sent", async () => {
    const { user, form, api } = await openForm();
    const send = vi.spyOn(api, "fileExpectation");
    const f = within(form);
    await ofWhom(form);
    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The notes are done.");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    expect(f.getByRole("combobox", { name: "Of whom" })).toHaveAccessibleDescription(/Choose who it is expected of: a person or a team\.$/);
    expect(send).not.toHaveBeenCalled();
  });

  it("should list a problem that names no field of the form above the buttons", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    api.fileExpectation = async () => {
      throw new DecisionsError({
        code: "invalid_input",
        message: "key: This key has already filed something else. Use a new key for an expectation.",
        problems: [{ field: "key", message: "This key has already filed something else. Use a new key for an expectation." }],
      });
    };
    const { user, form } = await openForm({ api });
    await user.selectOptions(await ofWhom(form), "person:lklimek");
    await user.click(within(form).getByRole("button", { name: "File the expectation" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent("This key has already filed something else.");
  });

  it("should send the same key again when a filing is tried twice from one form", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const real = api.fileExpectation.bind(api);
    const keys: string[] = [];
    let fail = true;
    api.fileExpectation = async (request) => {
      keys.push(request.key);
      if (fail) {
        fail = false;
        throw new DecisionsError({ code: "rate_limited", message: "Too many calls. Try again in a moment." });
      }
      return real(request);
    };
    const { user, form } = await openForm({ api });
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The wallet shows the new key type.");
    await user.selectOptions(await ofWhom(form), "person:lklimek");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    expect(await f.findByRole("alert")).toHaveTextContent("Too many calls. Try again in a moment.");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(keys).toHaveLength(2);
    expect(keys[0]).toBe(keys[1]);
  });

  it("should add what it is about with the link input's parsing, and a decision by its id", async () => {
    const { user, form, api } = await openForm();
    const send = vi.spyOn(api, "fileExpectation");
    const f = within(form);
    const about = within(f.getByRole("group", { name: "What it is about" }));
    const kind = about.getByRole("combobox", { name: "What kind" });
    expect(within(kind).getAllByRole("option").map((o) => o.textContent)).toEqual(["Epic", "Issue", "Pull request", "Decision"]);

    await user.type(about.getByRole("textbox", { name: "Epic" }), "nonsense");
    await user.click(about.getByRole("button", { name: "Add" }));
    expect(about.getByText("Use owner/name#123 or a github.com link.")).toBeInTheDocument();
    await user.clear(about.getByRole("textbox", { name: "Epic" }));
    await user.type(about.getByRole("textbox", { name: "Epic" }), "dashpay/platform#7005");
    await user.click(about.getByRole("button", { name: "Add" }));
    await user.selectOptions(kind, "pullRequest");
    await user.type(about.getByRole("textbox", { name: "Pull request" }), "https://github.com/dashpay/platform/pull/6101{Enter}");
    await user.selectOptions(kind, "decision");
    await user.type(about.getByRole("textbox", { name: "Decision" }), "d-15");
    await user.click(about.getByRole("button", { name: "Add" }));
    await user.type(about.getByRole("textbox", { name: "Decision" }), "D-999");
    await user.click(about.getByRole("button", { name: "Add" }));
    expect(about.getAllByRole("listitem").map((li) => li.querySelector("span")?.textContent)).toEqual([
      "Epic dashpay/platform#7005",
      "Pull request dashpay/platform#6101",
      "Decision D-15",
      "Decision D-999",
    ]);

    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The rename is merged.");
    await user.selectOptions(await ofWhom(form), "person:shumkov");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    // The register has no D-999: it says so beside that entry.
    await waitFor(() => expect(about.getAllByRole("listitem")[3]).toHaveTextContent("There is no decision D-999."));
    await user.click(about.getByRole("button", { name: "Remove Decision D-999" }));
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send.mock.calls[1][0].expectation.about).toEqual([
      { kind: "epic", repo: "dashpay/platform", number: 7005 },
      { kind: "pullRequest", repo: "dashpay/platform", number: 6101 },
      { kind: "decision", decision: "D-15" },
    ]);
  });

  it("should set and show the parent when opened from \"Add a sub-expectation\", and stay where it was opened", async () => {
    const rendered = await renderDecisions(<DecisionsDialogs />);
    const api = rendered.api;
    const parent = await api.expectation("E-7");
    const send = vi.spyOn(api, "fileExpectation");
    rendered.decisions.getState().setDialog({ kind: "newExpectation", parent });
    const form = await screen.findByRole("dialog", { name: "Add a sub-expectation" });
    const user = userEvent.setup();
    const f = within(form);
    expect(form).toHaveTextContent("Serves");
    expect(form).toHaveTextContent("E-7 The identity key cap change is ready to merge.");
    // It starts from the parent's date and project.
    expect(f.getByLabelText("By")).toHaveValue(parent.expectation.due);
    expect(f.getByRole("combobox", { name: /^Project/ })).toHaveValue("dashpay/platform");
    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The cap is reviewed.");
    await user.selectOptions(await ofWhom(form), "person:shumkov");
    await user.click(f.getByRole("button", { name: "Add the sub-expectation" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send.mock.calls[0][0].expectation).toMatchObject({ parent: "E-7", expectedOf: { kind: "person", login: "shumkov" } });
    // The page it was added from stays; nothing else opens.
    expect(rendered.app.getState().decisionScreen).toBeNull();
    expect((await api.expectation("E-7")).subExpectations).toEqual(["E-9"]);
  });

  it("should show the backend's refusal of a parent beside the parent", async () => {
    const rendered = await renderDecisions(<DecisionsDialogs />);
    // E-1 is expected of the mobile team's lead, not of the viewer.
    const parent = await rendered.api.expectation("E-1");
    rendered.decisions.getState().setDialog({ kind: "newExpectation", parent });
    const form = await screen.findByRole("dialog", { name: "Add a sub-expectation" });
    const user = userEvent.setup();
    await user.type(within(form).getByRole("textbox", { name: "What is expected" }), "A part of it.");
    await user.selectOptions(await ofWhom(form), "person:shumkov");
    await user.click(within(form).getByRole("button", { name: "Add the sub-expectation" }));
    expect(await within(form).findByText("Only lklimek, whom E-1 is expected of, can add a sub-expectation to it.")).toBeInTheDocument();
  });

  it("should say in one line that expectations need the team's service", async () => {
    const { form } = await openForm({ mock: { state: "unreachable" } });
    expect(await within(form).findByRole("status")).toHaveTextContent(EXPECTATIONS_NEED_SERVICE);
    // Neither list arrives, so there is nobody to choose.
    const of = within(form).getByRole("combobox", { name: "Of whom" });
    await waitFor(() => expect(within(of).getAllByRole("option").map((o) => o.textContent)).toEqual(["Choose a person or a team"]));
    expect(within(form).queryByRole("alert")).toBeNull();
  });

  it("should say the same when the service goes away before it is filed, and keep the form", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    api.fileExpectation = async () => {
      throw new DecisionsError({ code: "unavailable", message: "The decisions service could not be reached. Check your connection and try again." });
    };
    const { user, form } = await openForm({ api });
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The wallet shows the new key type.");
    await user.selectOptions(await ofWhom(form), "person:lklimek");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    expect(await f.findByRole("alert")).toHaveTextContent(EXPECTATIONS_NEED_SERVICE);
    expect(f.getByRole("textbox", { name: "What is expected" })).toHaveValue("The wallet shows the new key type.");
  });

  it("should be the same form in a sheet on a phone", async () => {
    const { user, form, app } = await openForm({ appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "What is expected" }), "The wallet shows the new key type.");
    await user.selectOptions(await ofWhom(form), "person:lklimek");
    await user.click(f.getByRole("button", { name: "File the expectation" }));
    await waitFor(() => expect(app.getState().decisionScreen).toMatchObject({ kind: "expectation", id: "E-9" }));
  });
});

describe("reading what an expectation is about", () => {
  it("should take the link input's shapes, and a decision's id", () => {
    expect(parseAbout("epic", "dashpay/platform#7005")).toEqual({ kind: "epic", repo: "dashpay/platform", number: 7005 });
    expect(parseAbout("issue", "https://github.com/dashpay/platform/issues/41")).toEqual({ kind: "issue", repo: "dashpay/platform", number: 41 });
    // A github.com link says by itself that it is a pull request.
    expect(parseAbout("issue", "https://github.com/dashpay/platform/pull/6101")).toEqual({ kind: "pullRequest", repo: "dashpay/platform", number: 6101 });
    expect(parseAbout("decision", "d-12")).toEqual({ kind: "decision", decision: "D-12" });
    expect(parseAbout("decision", "twelve")).toBe("A decision id looks like D-12.");
    expect(parseAbout("pullRequest", "")).toMatch(/^Enter what to link/);
  });
});
