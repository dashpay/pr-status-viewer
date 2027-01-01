import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { MOCK_VIEWER } from "../mock/data";
import { createMockDecisionsApi, type MockDecisionsApi } from "../mock/mockApi";
import { NEEDS_ME } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import type { TogetherStep } from "../types";
import { DecisionsArea } from "./DecisionsArea";

// D-14: the viewer decides it, and it can be undone. The mock's viewer is the CTO.
const ID = "D-14";
const CTO = MOCK_VIEWER;

const choose = (option: string): TogetherStep => ({ step: "choose", answer: { kind: "option", option }, note: null });
const involve = (login: string): TogetherStep => ({ step: "involve", login });
const agree: TogetherStep = { step: "answerOverride", agrees: true, note: null };

function mock(...steps: [string, TogetherStep][]): MockDecisionsApi {
  const api = createMockDecisionsApi({ latencyMs: 0 });
  for (const [who, step] of steps) api.decideTogetherAs(who, ID, step);
  return api;
}

const open = (api: MockDecisionsApi, extra: Parameters<typeof renderDecisions>[1] = {}) =>
  renderDecisions(<DecisionsArea />, { api, screen: { kind: "decision", id: ID, back: NEEDS_ME }, ...extra });
const panel = () => within(screen.getByRole("region", { name: "Deciding together" }));
const button = (name: string | RegExp) => panel().getByRole("button", { name });

describe("deciding with colleagues", () => {
  it("should show nothing of it until a colleague is involved, then take the answer out of one person's hands", async () => {
    const user = userEvent.setup();
    const { api } = await open(mock());
    expect(screen.queryByRole("region", { name: "Deciding together" })).toBeNull();
    expect(screen.getByRole("button", { name: "Give another answer" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Involve colleague…" }));
    const dialog = within(screen.getByRole("dialog", { name: "Involve colleague" }));
    await user.selectOptions(await dialog.findByRole("combobox", { name: "Colleague" }), await dialog.findByRole("option", { name: "lklimek" }));
    await user.click(dialog.getByRole("button", { name: "Involve" }));

    await waitFor(() => expect(panel().getByText("Waiting for a choice")).toBeInTheDocument());
    expect(panel().getByText(/You and lklimek have not chosen yet/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Give another answer" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Choose .*option/ })).toBeNull();
    expect((await api.read(ID)).decision.status.state).toBe("needsYou");
    // Handing it over would be a way out, so it is not offered.
    await user.click(screen.getByRole("button", { name: "More…" }));
    expect(screen.queryByRole("menuitem", { name: "Hand to a teammate…" })).toBeNull();
    expect(screen.getByRole("menuitem", { name: "Involve another colleague…" })).toBeInTheDocument();
  });

  it("should let the viewer choose, and make final what everyone chose", async () => {
    const user = userEvent.setup();
    const { api } = await open(mock([CTO, involve("lklimek")], ["lklimek", choose("A")]));
    await user.click(button("Choose"));
    const dialog = within(screen.getByRole("dialog", { name: "Your choice" }));
    expect(dialog.getByRole("button", { name: "Save your choice" })).toBeDisabled();
    await user.click(dialog.getByRole("radio", { name: /^A / }));
    await user.click(dialog.getByRole("button", { name: "Save your choice" }));
    await waitFor(() => expect(panel().getByText("Everyone agrees")).toBeInTheDocument());
    expect((await api.read(ID)).decision.outcome).toBeNull();

    await user.click(button("Make the final decision"));
    await user.click(within(screen.getByRole("dialog", { name: "Make the final decision" })).getByRole("button", { name: "Make it final" }));
    const answer = await screen.findByRole("region", { name: "The answer" });
    expect(answer).toHaveTextContent(`Everyone agreed: you and lklimek.`);
    expect(answer).toHaveTextContent(`Made final by ${CTO}`);
    // The choices stay as the record, with nothing left to do.
    expect(panel().queryByRole("button")).toBeNull();
  });

  it("should let someone agree with another person's own words exactly", async () => {
    const user = userEvent.setup();
    const { api } = await open(
      mock([CTO, involve("lklimek")], ["lklimek", { step: "choose", answer: { kind: "other", text: "Wait for 5.3." }, note: null }]),
    );
    await user.click(button("Choose"));
    const dialog = within(screen.getByRole("dialog", { name: "Your choice" }));
    await user.click(dialog.getByRole("radio", { name: "The same as lklimek: Wait for 5.3." }));
    await user.click(dialog.getByRole("button", { name: "Save your choice" }));
    await waitFor(() => expect(panel().getByText("Everyone agrees")).toBeInTheDocument());
    expect((await api.read(ID)).together?.finalAnswer).toEqual({ kind: "other", text: "Wait for 5.3." });
  });

  it("should say it is a deadlock and what an override still lacks", async () => {
    const api = mock([CTO, involve("lklimek")], [CTO, choose("A")], ["lklimek", choose("B")]);
    api.gradeAs(ID, "A");
    api.decideTogetherAs(CTO, ID, { step: "choose", answer: { kind: "other", text: "Neither." }, note: null });
    await open(api);
    expect(panel().getByText("Deadlock")).toBeInTheDocument();
    expect(panel().getByText(/No override yet: Nobody chose option A/)).toBeInTheDocument();
    expect(panel().queryByRole("button", { name: "Make the final decision" })).toBeNull();
    expect(panel().queryByRole("button", { name: "Ask for an override" })).toBeNull();
    expect(panel().queryByRole("button", { name: /Take lklimek out/ })).toBeNull();
  });

  it("should need three people against the CTO, and show who agreed", async () => {
    const api = mock([CTO, involve("lklimek")], [CTO, choose("A")], ["lklimek", choose("B")]);
    api.gradeAs(ID, "B");
    api.decideTogetherAs("lklimek", ID, { step: "askOverride", option: "B", reason: "It holds up the release." });
    await open(api);
    expect(panel().getByText(/0 of the 3 needed agreed so far/)).toBeInTheDocument();
    // The viewer is overruled, so they are not asked.
    expect(panel().queryByRole("button", { name: "Agree to the override" })).toBeNull();
    await act(async () => {
      for (const who of ["shumkov", "ana"]) api.decideTogetherAs(who, ID, agree);
    });
    await waitFor(() => expect(panel().getByText(/2 of the 3 needed/)).toBeInTheDocument());
    expect(() => api.decideTogetherAs("lklimek", ID, { step: "makeFinal", note: null })).toThrow(/deadlock/);
    await act(async () => {
      api.decideTogetherAs("bruno", ID, agree);
    });
    await waitFor(() => expect(panel().getByText("Override agreed")).toBeInTheDocument());
    await act(async () => {
      api.decideTogetherAs("lklimek", ID, { step: "makeFinal", note: null });
    });
    const answer = await screen.findByRole("region", { name: "The answer" });
    expect(answer).toHaveTextContent("An override, against the choice of you. Shumkov, ana and bruno agreed to it.");
  });

  it("should ask the override group from the page, and drop it in the open when a choice changes", async () => {
    const user = userEvent.setup();
    const api = mock([CTO, involve("lklimek")], [CTO, choose("B")], ["lklimek", choose("A")]);
    api.gradeAs(ID, "B");
    await open(api);
    await user.click(button("Ask for an override"));
    const dialog = within(screen.getByRole("dialog", { name: "Ask for an override" }));
    expect(dialog.getByRole("button", { name: "Ask the override group" })).toBeDisabled();
    await user.type(dialog.getByRole("textbox", { name: "Why" }), "It holds up the release.");
    await user.click(dialog.getByRole("button", { name: "Ask the override group" }));
    // Not the CTO's choice that loses, so one is enough.
    await waitFor(() => expect(panel().getByText(/0 of the 1 needed/)).toBeInTheDocument());
    await act(async () => {
      api.decideTogetherAs("lklimek", ID, { step: "choose", answer: { kind: "other", text: "Neither." }, note: null });
    });
    await waitFor(() => expect(panel().getByText("Deadlock")).toBeInTheDocument());
    expect(await screen.findByText(/no longer holds, because what it rested on changed/)).toBeInTheDocument();
  });

  it("should show one the viewer was only asked about in Needs me, and let them agree", async () => {
    const user = userEvent.setup();
    // lklimek decides D-20's kind of decision: find one of theirs that waits.
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const theirs = (await api.list({ decider: "lklimek", status: "needsYou" })).items[0].decision.id;
    const by = (who: string, step: TogetherStep) => api.decideTogetherAs(who, theirs, step);
    by("lklimek", involve("ana"));
    by("lklimek", choose("A"));
    by("ana", choose("B"));
    api.gradeAs(theirs, "B");
    expect((await api.needsMe()).map((v) => v.decision.id)).not.toContain(theirs);
    by("ana", { step: "askOverride", option: "B", reason: "It holds up the release." });
    expect((await api.needsMe()).map((v) => v.decision.id)).toContain(theirs);
    await renderDecisions(<DecisionsArea />, { api, screen: { kind: "decision", id: theirs, back: NEEDS_ME } });
    expect(panel().queryByRole("button", { name: "Choose" })).toBeNull();
    await user.click(button("Agree to the override"));
    await user.click(within(screen.getByRole("dialog", { name: "Agree to the override" })).getByRole("button", { name: "Agree" }));
    await waitFor(() => expect(panel().getByText("Override agreed")).toBeInTheDocument());
    expect(panel().queryByRole("button", { name: "Make the final decision" })).toBeNull();
  });

  it("should ask why before it closes one that others decide too", async () => {
    const user = userEvent.setup();
    const { api } = await open(mock([CTO, involve("lklimek")]));
    await user.click(screen.getByRole("button", { name: "More…" }));
    await user.click(screen.getByRole("menuitem", { name: "Withdraw…" }));
    const dialog = within(screen.getByRole("dialog", { name: `Withdraw ${ID}?` }));
    expect(dialog.getByRole("button", { name: "Withdraw" })).toBeDisabled();
    await user.type(dialog.getByRole("textbox"), "The release was cancelled.");
    await user.click(dialog.getByRole("button", { name: "Withdraw" }));
    await waitFor(async () => expect((await api.read(ID)).decision.status.state).toBe("withdrawn"));
  });

  it("should refuse an answer from one person, as the register does", async () => {
    const api = mock([CTO, involve("lklimek")]);
    const { version } = (await api.read(ID)).decision;
    await expect(api.recordOutcome(ID, { expectedVersion: version, answer: { kind: "option", option: "A" }, note: null })).rejects.toThrow(
      /one answer is not final/,
    );
  });

  it("should offer it on a phone, and never for a decision on this computer", async () => {
    const user = userEvent.setup();
    await open(mock(), { appInfo: PHONE });
    await user.click(screen.getByRole("button", { name: "More…" }));
    expect(screen.getByRole("menuitem", { name: "Involve colleague…" })).toBeInTheDocument();
  });

  it("should keep the viewer's next step in the bar at the foot of a phone", async () => {
    const user = userEvent.setup();
    const { api } = await open(mock([CTO, involve("lklimek")], ["lklimek", choose("A")]), { appInfo: PHONE });
    const bar = within(screen.getByRole("group", { name: "Actions" }));
    expect(bar.queryByRole("button", { name: "Decide" })).toBeNull();
    await user.click(bar.getByRole("button", { name: "Choose" }));
    const dialog = within(screen.getByRole("dialog", { name: "Your choice" }));
    await user.click(dialog.getByRole("radio", { name: /^A / }));
    await user.click(dialog.getByRole("button", { name: "Save your choice" }));
    await user.click(await bar.findByRole("button", { name: "Make the final decision" }));
    await user.click(within(screen.getByRole("dialog", { name: "Make the final decision" })).getByRole("button", { name: "Make it final" }));
    await waitFor(async () => expect((await api.read(ID)).decision.status.state).toBe("decided"));
    expect(bar.queryByRole("button", { name: "Make the final decision" })).toBeNull();
  });

  it("should lead someone asked about an override to it on a phone, not answer it from the bar", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const theirs = (await api.list({ decider: "lklimek", status: "needsYou" })).items[0].decision.id;
    const by = (who: string, step: TogetherStep) => api.decideTogetherAs(who, theirs, step);
    by("lklimek", involve("ana"));
    by("lklimek", choose("A"));
    by("ana", choose("B"));
    api.gradeAs(theirs, "B");
    by("ana", { step: "askOverride", option: "B", reason: "It holds up the release." });
    await renderDecisions(<DecisionsArea />, { api, appInfo: PHONE, screen: { kind: "decision", id: theirs, back: NEEDS_ME } });
    const bar = within(screen.getByRole("group", { name: "Actions" }));
    expect(bar.getByRole("button", { name: "See the override" })).toBeInTheDocument();
    expect(bar.queryByRole("button", { name: "Agree to the override" })).toBeNull();
    // Once they answered, nothing of it waits for them.
    await act(async () => {
      by(CTO, { step: "answerOverride", agrees: false, note: null });
    });
    await waitFor(() => expect(bar.queryByRole("button", { name: "See the override" })).toBeNull());
  });

  it("should not offer it for a local decision", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const local = (await api.needsMe()).find((v) => v.decision.id.startsWith("L-"))!.decision.id;
    await renderDecisions(<DecisionsArea />, { api, screen: { kind: "decision", id: local, back: NEEDS_ME } });
    expect(screen.queryByRole("button", { name: "Involve colleague…" })).toBeNull();
    expect(() => api.decideTogetherAs(CTO, local, involve("ana"))).toThrow(/one computer only/);
  });
});
