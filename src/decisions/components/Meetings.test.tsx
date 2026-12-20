import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { MEETINGS_NEED_SERVICE } from "../state/store";
import { MOCK_QUEUE_FAILED, MOCK_QUEUE_PRESS_DRAFT_IT, MOCK_QUEUE_RUNNER_OFF } from "../mock/meetings";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsNav } from "./DecisionsNav";
import { Meetings } from "./Meetings";

const row = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row="${id}"]`)!;
const queued = (id: string) => document.querySelector<HTMLElement>(`[data-mq="${id}"]`)!;
/** The sections shown, top to bottom, each with the ids of its rows. */
const sections = () =>
  screen
    .getAllByRole("region")
    .filter((r) => r.classList.contains("dl-fold"))
    .map((r) => [
      within(r).getByRole("heading").textContent?.replace(/\s+/g, " ").trim(),
      Array.from(r.querySelectorAll<HTMLElement>("[data-dl-row]")).map((x) => x.dataset.dlRow),
    ]);

async function open(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<Meetings />, options);
  await waitFor(() => expect(rendered.decisions.getState().meetingList.loaded).toBe(true));
  return rendered;
}

describe("the Meetings list", () => {
  it("should show the meetings with drafts waiting for the viewer, newest first", async () => {
    await open();
    expect(sections()).toEqual([["Waiting for you 2", ["M-4", "M-3"]]]);
    expect(screen.getByText("2 meetings with drafts waiting")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Waiting for you" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "All" })).toHaveAttribute("aria-pressed", "false");
    // Another person's meeting is never listed.
    expect(row("M-1")).toBeNull();
  });

  it("should give each row its title, when it was held, its source, how many drafts wait and when they expire", async () => {
    await open();
    const standup = row("M-4");
    expect(within(standup).getByText("Platform standup")).toBeInTheDocument();
    expect(standup).toHaveTextContent("M-4");
    expect(standup).toHaveTextContent("Held ");
    expect(standup).toHaveTextContent("Pasted");
    expect(standup).toHaveTextContent("4 drafts waiting");
    expect(standup).toHaveTextContent("Expire in 13 days");
    const wallet = row("M-3");
    expect(wallet).toHaveTextContent("Transcript and notes from Google Meet");
    expect(wallet).toHaveTextContent("1 draft waiting");
    expect(wallet).toHaveTextContent("Expire in 11 days");
  });

  it("should switch to all of them, with the ones where nothing waits apart", async () => {
    const user = userEvent.setup();
    const { decisions } = await open();
    await user.click(screen.getByRole("button", { name: "All" }));
    await waitFor(() => expect(decisions.getState().meetingList).toMatchObject({ show: "all", loading: false }));
    expect(sections()).toEqual([
      ["Waiting for you 2", ["M-4", "M-3"]],
      ["Nothing waiting 1", ["M-2"]],
    ]);
    expect(row("M-2")).toHaveTextContent("Nothing waiting");
    expect(row("M-2")).not.toHaveTextContent("Expire");
    expect(screen.getByText("3 meetings")).toBeInTheDocument();
  });

  it("should open a meeting with Back to the list", async () => {
    const user = userEvent.setup();
    const { app } = await open();
    await user.click(row("M-4"));
    expect(app.getState().decisionScreen).toEqual({ kind: "meeting", id: "M-4", back: { kind: "meetings" } });
  });

  it("should say in one line that meetings need the team's service when it does not answer", async () => {
    await open({ mock: { state: "unreachable" } });
    expect(screen.getByText(MEETINGS_NEED_SERVICE)).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("should count the drafts that wait in the sidebar", async () => {
    await renderDecisions(<DecisionsNav />);
    const nav = screen.getByRole("navigation", { name: "Decisions" });
    await waitFor(() => expect(within(nav).getByRole("button", { name: /^Meetings/ })).toHaveAccessibleName("Meetings 5 drafts waiting"));
    const labels = within(nav)
      .getAllByRole("button")
      .map((b) => b.querySelector(".nav-label")?.textContent)
      .filter(Boolean);
    expect(labels.indexOf("Meetings")).toBe(labels.indexOf("Roadmap") + 1);
  });
});

describe("bringing in a meeting and the meetings on this computer", () => {
  it("should offer Bring in a meeting in the desktop app, and open its form", async () => {
    const user = userEvent.setup();
    const { decisions } = await open();
    await user.click(screen.getByRole("button", { name: "Bring in a meeting" }));
    expect(decisions.getState().dialog).toEqual({ kind: "bringInMeeting" });
  });

  it("should list the meetings on this computer with where each stands in words, and why", async () => {
    await open();
    const queue = screen.getByRole("region", { name: /On this computer/ });
    await waitFor(() => expect(queued("mq_3f2a")).not.toBeNull());
    expect(queue).toHaveTextContent("The text of these meetings is only on this computer.");
    expect(within(queued("mq_7d1e")).getByText("Being drafted")).toBeInTheDocument();
    expect(within(queued("mq_3f2a")).getByText("Waiting to be drafted")).toBeInTheDocument();
    // The runner is off, so that is why it waits.
    expect(queued("mq_3f2a")).toHaveTextContent(MOCK_QUEUE_RUNNER_OFF);
    expect(within(queued("mq_9b4c")).getByText("Drafting failed")).toBeInTheDocument();
    expect(queued("mq_9b4c")).toHaveTextContent(MOCK_QUEUE_FAILED);
    expect(queued("mq_3f2a")).toHaveTextContent("18,420 characters");
    expect(queued("mq_3f2a")).toHaveTextContent("Deleted from this computer by");
  });

  it("should offer Draft it only for a meeting read from Google, and draft it once pressed", async () => {
    const user = userEvent.setup();
    const { api } = await open();
    await waitFor(() => expect(queued("mq_5c8e")).not.toBeNull());
    for (const id of ["mq_7d1e", "mq_3f2a", "mq_9b4c"]) expect(within(queued(id)).queryByRole("button", { name: /^Draft it/ })).toBeNull();
    // With the runner off, the backend says why in one sentence.
    await user.click(within(queued("mq_5c8e")).getByRole("button", { name: "Draft it: Wallet review" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(MOCK_QUEUE_RUNNER_OFF);
    await api.setRunnerSettings({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: true, answerWhatsLeft: false, runQa: false });
    const draft = vi.spyOn(api, "draftMeeting");
    await user.click(within(queued("mq_5c8e")).getByRole("button", { name: "Draft it: Wallet review" }));
    expect(draft).toHaveBeenCalledWith("mq_5c8e");
    await waitFor(() => expect(within(queued("mq_5c8e")).queryByRole("button", { name: /^Draft it/ })).toBeNull());
    expect(queued("mq_5c8e")).not.toHaveTextContent(MOCK_QUEUE_PRESS_DRAFT_IT);
  });

  it("should delete a meeting's text from this computer now", async () => {
    const user = userEvent.setup();
    const { api } = await open();
    await waitFor(() => expect(queued("mq_9b4c")).not.toBeNull());
    const forget = vi.spyOn(api, "forgetMeeting");
    await user.click(within(queued("mq_9b4c")).getByRole("button", { name: "Delete now: Release planning" }));
    expect(forget).toHaveBeenCalledWith("mq_9b4c");
    await waitFor(() => expect(queued("mq_9b4c")).toBeNull());
    expect(queued("mq_3f2a")).not.toBeNull();
  });

  it("should read the meetings on this computer again every ten seconds while the list shows", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { api } = await open();
      const read = vi.spyOn(api, "meetingQueue");
      await vi.advanceTimersByTimeAsync(10_000);
      expect(read).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(read).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("should offer neither on a phone, nor on the web page", async () => {
    await open({ appInfo: PHONE });
    expect(screen.queryByRole("button", { name: "Bring in a meeting" })).toBeNull();
    expect(screen.queryByRole("region", { name: /On this computer/ })).toBeNull();
    // The meetings themselves and their drafts are there.
    expect(row("M-4")).not.toBeNull();
  });

  it("should offer neither on the web page", async () => {
    await open({ mock: { mode: "web" } });
    expect(screen.queryByRole("button", { name: "Bring in a meeting" })).toBeNull();
    expect(screen.queryByRole("region", { name: /On this computer/ })).toBeNull();
    expect(row("M-4")).not.toBeNull();
  });
});
