import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { renderDecisions } from "../testUtils";
import { BRING_IN_EXPLAINED, BRING_IN_NEEDS_RUNNER, BringInMeetingDialog } from "./BringInMeetingDialog";

const ON = { enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: true, answerWhatsLeft: false, runQa: false };

async function openForm({ on = true }: { on?: boolean } = {}) {
  const onClose = vi.fn();
  const rendered = await renderDecisions(<BringInMeetingDialog onClose={onClose} />);
  if (on) {
    await act(async () => {
      await rendered.decisions.getState().setRunner(ON);
    });
  }
  const form = await screen.findByRole("dialog", { name: "Bring in a meeting" });
  return { ...rendered, onClose, form, f: within(form), user: userEvent.setup() };
}

describe("bringing in a meeting", () => {
  it("should say the text stays on this computer, is drafted by an agent thread, and is deleted once drafted or after 24 hours", async () => {
    const { form, f } = await openForm();
    expect(form).toHaveTextContent(BRING_IN_EXPLAINED);
    expect(BRING_IN_EXPLAINED).toMatch(/stays on this computer/);
    expect(BRING_IN_EXPLAINED).toMatch(/agent thread/);
    expect(BRING_IN_EXPLAINED).toMatch(/after 24 hours/);
    expect(f.getByRole("textbox", { name: "Transcript or notes" })).toHaveAccessibleDescription(/0 of 200,000 characters/);
  });

  it("should count the characters as they are typed, and say plainly when the text is too long", async () => {
    const { f, user } = await openForm();
    const text = f.getByRole("textbox", { name: "Transcript or notes" });
    await user.type(text, "Bruno: done.");
    expect(f.getByText("12 of 200,000 characters")).toBeInTheDocument();
    // A paste, not keystrokes.
    fireEvent.change(text, { target: { value: "x".repeat(200_005) } });
    expect(f.getByText("200,005 of 200,000 characters: 5 too many")).toBeInTheDocument();
    expect(text).toHaveAttribute("aria-invalid", "true");
    await user.type(f.getByRole("textbox", { name: "Title" }), "Platform standup");
    await user.click(f.getByRole("button", { name: "Bring it in" }));
    expect(f.getByText("The text is 5 characters over the most this takes.")).toBeInTheDocument();
  });

  it("should keep the text on this computer and add it to the meetings there", async () => {
    const { f, user, api, decisions, onClose } = await openForm();
    const bringIn = vi.spyOn(api, "bringInMeeting");
    await user.type(f.getByRole("textbox", { name: "Title" }), "Platform standup");
    await user.type(f.getByRole("textbox", { name: "Transcript or notes" }), "Bruno: I can have the sync fix merged by Tuesday.");
    await user.click(f.getByRole("button", { name: "Bring it in" }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(bringIn).toHaveBeenCalledTimes(1);
    const [request] = bringIn.mock.calls[0];
    expect(request).toMatchObject({ title: "Platform standup", text: "Bruno: I can have the sync fix merged by Tuesday." });
    expect(Number.isNaN(Date.parse(request.heldAt))).toBe(false);
    await waitFor(() => expect(decisions.getState().meetingQueue.entries[0]).toMatchObject({ title: "Platform standup", state: "waiting" }));
  });

  it("should ask for a title and some text before anything is sent", async () => {
    const { f, user, api } = await openForm();
    const bringIn = vi.spyOn(api, "bringInMeeting");
    await user.click(f.getByRole("button", { name: "Bring it in" }));
    expect(f.getByText("Give the meeting a title.")).toBeInTheDocument();
    expect(f.getByText("Paste the meeting's transcript or notes.")).toBeInTheDocument();
    expect(bringIn).not.toHaveBeenCalled();
  });

  it("should be disabled, and say why, while a switch it needs is off", async () => {
    const { form, f, decisions } = await openForm({ on: false });
    await waitFor(() => expect(form).toHaveTextContent(BRING_IN_NEEDS_RUNNER));
    expect(f.getByRole("textbox", { name: "Transcript or notes" })).toBeDisabled();
    expect(f.getByRole("button", { name: "Bring it in" })).toBeDisabled();
    // The runner on is not enough: drafting from meetings has its own switch.
    await act(async () => {
      await decisions.getState().setRunner({ ...ON, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    });
    expect(form).toHaveTextContent(BRING_IN_NEEDS_RUNNER);
    await act(async () => {
      await decisions.getState().setRunner(ON);
    });
    expect(form).not.toHaveTextContent(BRING_IN_NEEDS_RUNNER);
    expect(f.getByRole("textbox", { name: "Transcript or notes" })).toBeEnabled();
  });
});
