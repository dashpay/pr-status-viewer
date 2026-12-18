import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { MEETING_CHANGED_NOTICE } from "../state/store";
import { MOCK_VIEWER } from "../mock/data";
import { PHONE, renderDecisions } from "../testUtils";
import type { RecordRef } from "../types";
import { MeetingPage } from "./MeetingPage";

const DAY = 86_400_000;
const day = (offset: number) => new Date(Date.now() + offset * DAY).toISOString().slice(0, 10);
const card = (id: string) => document.querySelector<HTMLElement>(`[data-draft="${id}"]`)!;

async function open(id = "M-4", options: Parameters<typeof renderDecisions>[1] = {}) {
  const onOpenRecord = vi.fn<(record: RecordRef) => void>();
  const onBack = vi.fn();
  const rendered = await renderDecisions(<MeetingPage id={id} backLabel="Meetings" onBack={onBack} onOpenRecord={onOpenRecord} />, options);
  await waitFor(() => expect(rendered.decisions.getState().meetings[id]).toBeDefined());
  await waitFor(() => expect(card("d1")).not.toBeNull());
  return { ...rendered, onOpenRecord, onBack, user: userEvent.setup() };
}

/** Sets a date field, which a person fills with the date picker. */
async function setDate(user: ReturnType<typeof userEvent.setup>, field: HTMLElement, value: string) {
  await user.clear(field);
  await user.type(field, value);
}

describe("a meeting's page", () => {
  it("should say what the meeting was, the drafting thread's notes as plain text, what was not kept, and when the waiting drafts expire", async () => {
    await open();
    expect(screen.getByRole("heading", { level: 2, name: "Platform standup" })).toBeInTheDocument();
    const page = screen.getByRole("article", { name: "Meeting M-4" });
    expect(page).toHaveTextContent("Pasted");
    expect(page).toHaveTextContent("4 drafts waiting");
    expect(page).toHaveTextContent("Expire in 13 days");
    expect(page).toHaveTextContent("Only you see this meeting.");
    expect(screen.getByText("Two people spoke over each other at the end; I left that part out.")).toBeInTheDocument();
    expect(page).toHaveTextContent("1 thing the drafting thread reported was not kept");
    expect(Array.from(document.querySelectorAll<HTMLElement>("[data-draft]")).map((d) => d.dataset.draft)).toEqual(["d1", "d2", "d3", "d4"]);
  });

  it("should show each draft's kind in words, what it proposes, the words it came from, and who it is filed as", async () => {
    await open();
    const expectation = card("d1");
    expect(within(expectation).getByText("Expectation")).toHaveClass("pill");
    expect(within(expectation).getByRole("heading", { name: "The wallet sync fix is merged" })).toBeInTheDocument();
    expect(expectation).toHaveTextContent("It blocks the next testnet build.");
    expect(expectation).toHaveTextContent("Of whombruno");
    expect(expectation).toHaveTextContent("Projectdashpay/platform");
    expect(within(expectation).getByText("Bruno: I can have the sync fix merged before the end of the week.").tagName).toBe("BLOCKQUOTE");
    expect(expectation).toHaveTextContent("Said by Bruno");
    expect(expectation).toHaveTextContent("You expect this of bruno.");
    expect(within(expectation).getByRole("button", { name: "Confirm" })).toBeInTheDocument();

    expect(card("d2")).toHaveTextContent("Answers to pickYes · No");
    expect(card("d2")).toHaveTextContent("You ask petra.");
    // A question is filed with no date, so its card shows none.
    expect(Array.from(card("d2").querySelectorAll("dt")).map((term) => term.textContent)).not.toContain("By");
    // A decision always needs its options written out.
    expect(within(card("d3")).getByRole("button", { name: "Complete and confirm" })).toBeInTheDocument();
    expect(card("d3")).toHaveTextContent("Decideryou");
    expect(card("d3")).toHaveTextContent("You file this decision for the team, and you decide it.");
    // The meeting named someone the register does not know, and gave no date.
    expect(card("d4")).toHaveTextContent("Not matched: the mobile people");
    expect(card("d4")).toHaveTextContent("ByNo date given");
  });

  it("should confirm a complete expectation in one click, as the proposal stands, at the version the page showed", async () => {
    const { user, api, decisions, onOpenRecord } = await open();
    const confirm = vi.spyOn(api, "confirmMeetingDraft");
    await user.click(within(card("d1")).getByRole("button", { name: "Confirm" }));
    await waitFor(() => expect(card("d1")).toHaveTextContent(/Confirmed as E-\d+/));
    expect(confirm).toHaveBeenCalledWith("M-4", "d1", { expectedVersion: 1, filing: null });
    // Settled: what it said is gone.
    expect(card("d1")).not.toHaveTextContent("The wallet sync fix is merged");
    expect(within(card("d1")).queryByRole("button", { name: "Confirm" })).toBeNull();
    const id = (decisions.getState().meetings["M-4"].meeting.drafts[0].state as { record: RecordRef }).record.id;
    expect((await api.expectation(id)).expectation.expectedBy).toBe(MOCK_VIEWER);
    await user.click(within(card("d1")).getByRole("button", { name: id }));
    expect(onOpenRecord).toHaveBeenCalledWith({ kind: "expectation", id });
    expect(screen.getByRole("article", { name: "Meeting M-4" })).toHaveTextContent("3 drafts waiting");
  });

  it("should open the completion form for a decision, and send it as a decision for the team", async () => {
    const { user, api } = await open();
    const confirm = vi.spyOn(api, "confirmMeetingDraft");
    await user.click(within(card("d3")).getByRole("button", { name: "Complete and confirm" }));
    const form = await screen.findByRole("dialog", { name: "Complete the decision" });
    const f = within(form);
    expect(confirm).not.toHaveBeenCalled();
    expect(f.getByRole("textbox", { name: "Question" })).toHaveValue("Which host runs the decisions service?");
    expect(form).toHaveTextContent("Ana: Sam will decide where the decisions service runs.");
    expect(form).toHaveTextContent("You file this decision for the team, and you decide it.");
    // Each option the meeting named, by its title, to be written out.
    for (const [name, title] of [
      ["Option A", "A small server"],
      ["Option B", "The build Mac"],
    ]) {
      const option = within(f.getByRole("region", { name }));
      expect(option.getByRole("textbox", { name: "Title" })).toHaveValue(title);
      await user.type(option.getByRole("textbox", { name: "What it means" }), `Run it on ${title.toLowerCase()}.`);
      await user.type(option.getByRole("textbox", { name: "What happens next if it is chosen" }), "Set it up this week.");
    }
    await user.click(f.getByRole("button", { name: "Confirm" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(confirm).toHaveBeenCalledTimes(1);
    const [meeting, draft, request] = confirm.mock.calls[0];
    expect([meeting, draft, request.expectedVersion]).toEqual(["M-4", "d3", 1]);
    expect(request.filing).toMatchObject({
      kind: "decision",
      filing: {
        question: "Which host runs the decisions service?",
        whyItMatters: "The team needs one place for it before January.",
        decider: MOCK_VIEWER,
        visibility: "team",
        options: [
          { id: "A", title: "A small server", whatItMeans: "Run it on a small server." },
          { id: "B", title: "The build Mac", whatItMeans: "Run it on the build mac." },
        ],
      },
    });
    await waitFor(() => expect(card("d3")).toHaveTextContent(/Confirmed as D-\d+/));
  });

  it("should open the completion form with what is missing when the backend cannot file the proposal as it stands", async () => {
    const { user, api } = await open();
    const confirm = vi.spyOn(api, "confirmMeetingDraft");
    await user.click(within(card("d4")).getByRole("button", { name: "Confirm" }));
    const form = await screen.findByRole("dialog", { name: "Complete the expectation" });
    const f = within(form);
    expect(confirm).toHaveBeenCalledWith("M-4", "d4", { expectedVersion: 1, filing: null });
    expect(f.getByText("Name whom it is expected of.")).toBeInTheDocument();
    expect(f.getByText("Give the date it is expected by.")).toBeInTheDocument();
    expect(form).toHaveTextContent("The meeting named “the mobile people”");
    const of = f.getByRole("combobox", { name: "Of whom" });
    await waitFor(() => expect(within(of).getAllByRole("option").length).toBeGreaterThan(2));
    await user.selectOptions(of, "team:mobile");
    expect(form).toHaveTextContent("You expect this of the mobile team.");
    await setDate(user, f.getByLabelText("By"), day(6));
    await user.click(f.getByRole("button", { name: "Confirm" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(confirm.mock.calls[1][2]).toMatchObject({
      expectedVersion: 1,
      filing: { kind: "expectation", filing: { what: "The iOS build moves to the new signing key", expectedOf: { kind: "team", team: "mobile" }, due: day(6) } },
    });
    await waitFor(() => expect(card("d4")).toHaveTextContent(/Confirmed as E-\d+/));
  });

  it("should save an edit with the proposal and the version the page showed", async () => {
    const { user, api } = await open();
    const edit = vi.spyOn(api, "editMeetingDraft");
    await user.click(within(card("d1")).getByRole("button", { name: "Edit" }));
    const form = within(screen.getByRole("form", { name: "Edit draft d1" }));
    const text = form.getByRole("textbox", { name: "What is expected" });
    await user.clear(text);
    await user.type(text, "The wallet sync fix is merged and released");
    await setDate(user, form.getByLabelText(/^By/), day(5));
    await user.click(form.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(within(card("d1")).getByRole("heading", { name: "The wallet sync fix is merged and released" })).toBeInTheDocument());
    expect(edit).toHaveBeenCalledWith("M-4", "d1", {
      expectedVersion: 1,
      proposal: {
        kind: "expectation",
        text: "The wallet sync fix is merged and released",
        detail: "It blocks the next testnet build.",
        who: { kind: "person", login: "bruno" },
        whoNamed: "Bruno",
        due: day(5),
        options: [],
        project: "dashpay/platform",
      },
    });
    expect(within(card("d1")).getByText("Edited")).toBeInTheDocument();
  });

  it("should discard a draft once the person says so, and erase what it said", async () => {
    const { user, api } = await open();
    const discard = vi.spyOn(api, "discardMeetingDraft");
    await user.click(within(card("d2")).getByRole("button", { name: "Discard" }));
    expect(card("d2")).toHaveTextContent("Discard this draft? What it says is erased for good.");
    await user.click(within(card("d2")).getByRole("button", { name: "Keep it" }));
    expect(discard).not.toHaveBeenCalled();
    await user.click(within(card("d2")).getByRole("button", { name: "Discard" }));
    await user.click(within(card("d2")).getByRole("button", { name: "Discard it" }));
    await waitFor(() => expect(card("d2")).toHaveTextContent("Discarded"));
    expect(discard).toHaveBeenCalledWith("M-4", "d2", { expectedVersion: 1 });
    expect(card("d2")).not.toHaveTextContent("light client");
  });

  it("should show settled drafts with no content: confirmed with a link to the record, discarded, expired", async () => {
    const { user, onOpenRecord } = await open("M-3");
    expect(card("d1")).toHaveTextContent("Confirmed as Q-5");
    expect(card("d1")).not.toHaveTextContent("Xcode");
    await user.click(within(card("d1")).getByRole("button", { name: "Q-5" }));
    expect(onOpenRecord).toHaveBeenCalledWith({ kind: "question", id: "Q-5" });
    expect(card("d2")).toHaveTextContent("Discarded");
    expect(card("d2")).not.toHaveTextContent("release notes");
    expect(within(card("d2")).queryByRole("button")).toBeNull();
    expect(card("d3")).toHaveTextContent("Confirm");
  });

  it("should show drafts left too long as expired, and the notes gone with them", async () => {
    await open("M-2");
    expect(card("d1")).toHaveTextContent("Expired");
    expect(card("d1")).not.toHaveTextContent("faucet");
    expect(screen.getByRole("article", { name: "Meeting M-2" })).toHaveTextContent("Nothing waiting");
    expect(screen.queryByText(/microphone/)).toBeNull();
  });

  it("should read the meeting again and say so in one sentence when it changed before a confirmation", async () => {
    const { user, api, decisions } = await open();
    (await api.meetingsMock()).simulateMeetingChange("M-4", false);
    await user.click(within(card("d1")).getByRole("button", { name: "Confirm" }));
    expect(await screen.findByText(MEETING_CHANGED_NOTICE)).toBeInTheDocument();
    expect(decisions.getState().meetings["M-4"].meeting.version).toBe(2);
    // Nothing was confirmed; it can be tried again on what shows now.
    expect(within(card("d1")).getByRole("button", { name: "Confirm" })).toBeInTheDocument();
    await user.click(within(card("d1")).getByRole("button", { name: "Confirm" }));
    await waitFor(() => expect(card("d1")).toHaveTextContent(/Confirmed as E-\d+/));
    expect(screen.queryByText(MEETING_CHANGED_NOTICE)).toBeNull();
  });

  it("should read itself again on a change event for a meeting", async () => {
    const { api, decisions } = await open();
    act(() => {
      void api.meetingsMock().then((m) => m.simulateMeetingChange("M-4"));
    });
    await waitFor(() => expect(decisions.getState().meetings["M-4"].meeting.version).toBe(2));
  });

  it("should be a full screen on a phone, with confirm, edit and discard", async () => {
    const { onBack, user } = await open("M-4", { appInfo: PHONE });
    const sheet = screen.getByRole("dialog", { name: "M-4" });
    expect(within(sheet).getByRole("heading", { level: 2, name: "Platform standup" })).toBeInTheDocument();
    for (const name of ["Confirm", "Edit", "Discard"]) expect(within(card("d1")).getByRole("button", { name })).toBeInTheDocument();
    await user.click(within(sheet).getByRole("button", { name: "Back" }));
    expect(onBack).toHaveBeenCalled();
  });
});
