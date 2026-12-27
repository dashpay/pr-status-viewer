import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { renderDecisions } from "../testUtils";
import { Inbox } from "./Inbox";
import { DecisionsDialogs } from "./DecisionsDialogs";

const draft = (question: RegExp) => screen.getByText(question).closest("li") as HTMLElement;

describe("the inbox", () => {
  it("should list new drafts, newest first, with the quote, the thread and the proposal", async () => {
    await renderDecisions(<Inbox />);
    const items = within(screen.getByRole("region", { name: "Inbox" })).getAllByRole("listitem").filter((li) => li.classList.contains("dl-draft"));
    expect(items.map((li) => li.querySelector(".dl-draft__question")?.textContent)).toEqual([
      "Should the error codes be renumbered in protocol version 16?",
      "Should the Swift wrapper wait for the FFI rename?",
      "Should a follow-up issue be opened for the Kotlin test flake?",
    ]);
    const first = within(items[0]);
    expect(first.getByText(/Renumbering is cleaner but breaks the JS SDK's switch/)).toBeInTheDocument();
    expect(first.getByText("thr_err_codes")).toBeInTheDocument();
    expect(first.getByRole("list", { name: "Proposed options" })).toHaveTextContent("A Keep the old numbers");
    expect(screen.getByText("3 drafts found in threads")).toBeInTheDocument();
  });

  it("should open the new-decision form filled in from the draft, and file it", async () => {
    const user = userEvent.setup();
    const { decisions, app } = await renderDecisions(
      <>
        <Inbox />
        <DecisionsDialogs />
      </>,
    );
    await user.click(within(draft(/error codes be renumbered/)).getByRole("button", { name: "File it" }));
    const form = screen.getByRole("dialog", { name: "File this draft" });
    expect(within(form).getByRole("textbox", { name: "Question" })).toHaveValue("Should the error codes be renumbered in protocol version 16?");
    expect(within(form).getByRole("textbox", { name: "Area" })).toHaveValue("dpp");
    expect(within(form).getAllByRole("textbox", { name: "Title" }).map((t) => (t as HTMLInputElement).value)).toEqual(["Keep the old numbers", "Renumber them"]);
    // The thread called it restricted, and filing it does not show it to the whole team.
    expect(within(form).getByRole("radio", { name: /^Restricted/ })).toBeChecked();
    await user.type(within(form).getByRole("textbox", { name: "Why it matters" }), "The JS SDK switches on them.");
    await user.click(within(form).getByRole("button", { name: "File it" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(decisions.getState().inbox.map((d) => d.id)).not.toContain("i3");
    const screenNow = app.getState().decisionScreen;
    expect(screenNow).toMatchObject({ kind: "decision", id: expect.stringMatching(/^S-/) });
  });

  it("should dismiss a draft with one of the short reasons", async () => {
    const user = userEvent.setup();
    const { decisions, api } = await renderDecisions(<Inbox />);
    await user.click(within(draft(/Swift wrapper wait/)).getByRole("button", { name: "Dismiss" }));
    const dialog = screen.getByRole("dialog", { name: "Dismiss this draft?" });
    expect(within(dialog).getAllByRole("radio").map((r) => r.parentElement?.textContent)).toEqual([
      "Not a decision",
      "Already decided",
      "Duplicate",
      "Another reason",
    ]);
    await user.click(within(dialog).getByRole("radio", { name: "Already decided" }));
    await user.click(within(dialog).getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(decisions.getState().inbox.map((d) => d.id)).toEqual(["i3", "i1"]);
    const dismissed = await api.inbox({ state: "dismissed" });
    expect(dismissed.items.find((d) => d.id === "i2")?.state).toMatchObject({ state: "dismissed", reason: "Already decided" });
  });

  it("should take a reason in the person's own words", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<Inbox />);
    await user.click(within(draft(/Kotlin test flake/)).getByRole("button", { name: "Dismiss" }));
    const dialog = screen.getByRole("dialog", { name: "Dismiss this draft?" });
    await user.click(within(dialog).getByRole("radio", { name: "Another reason" }));
    const submit = within(dialog).getByRole("button", { name: "Dismiss" });
    expect(submit).toBeDisabled();
    await user.type(within(dialog).getByRole("textbox", { name: "The reason" }), "The agent can open it itself.");
    await user.click(submit);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const dismissed = await api.inbox({ state: "dismissed" });
    expect(dismissed.items.find((d) => d.id === "i1")?.state).toMatchObject({ reason: "The agent can open it itself." });
  });

  it("should say so calmly when there is nothing to look at", async () => {
    await renderDecisions(<Inbox />, { mock: { state: "empty" } });
    expect(screen.getByRole("status")).toHaveTextContent(/^Nothing to look at\./);
  });
});
