import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { dayText } from "../lib/expectationText";
import { EXPECTATIONS_NEED_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { Expectations } from "./Expectations";

const DAY = 86_400_000;
const day = (offset: number) => dayText(new Date(Date.now() + offset * DAY).toISOString().slice(0, 10));

const row = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row="${id}"]`)!;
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
  const rendered = await renderDecisions(<Expectations />, options);
  await waitFor(() => expect(rendered.decisions.getState().expectationList.loaded).toBe(true));
  return rendered;
}

describe("the Expectations list", () => {
  it("should show the open ones in four sections, in order, each only when it has rows", async () => {
    await open();
    expect(sections()).toEqual([
      ["Waiting on you 2", ["E-5", "E-4"]],
      ["You expect 1", ["E-1"]],
      ["Expected of you 1", ["E-7"]],
      ["Everyone else's 2", ["E-2", "E-3"]],
    ]);
    expect(screen.getByText("6 expectations open")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Closed" })).toHaveAttribute("aria-pressed", "false");
  });

  it("should put a sub-expectation right after the one it serves, with an arrow and one step in, when both are in the same section", async () => {
    await open();
    // E-3 serves E-2, and both are everyone else's.
    const nested = row("E-3");
    expect(nested).toHaveAttribute("data-ex-depth", "1");
    expect(within(nested).getByRole("img", { name: "Serves E-2" })).toHaveTextContent("↳");
    expect(nested.style.getPropertyValue("--ex-depth")).toBe("1");
    // E-2 serves E-1, which is in another section: it stays at the left edge, without an arrow.
    expect(row("E-2")).not.toHaveAttribute("data-ex-depth");
    expect(within(row("E-2")).queryByRole("img")).toBeNull();
    expect(within(row("E-1")).queryByRole("img")).toBeNull();
  });

  it("should give each row its id, what is expected, who expects it of whom, the date, how it stands, whose answer it waits on and its sub-expectations", async () => {
    await open();
    const feature = row("E-1");
    expect(within(feature).getByText("E-1")).toBeInTheDocument();
    expect(within(feature).getByText("Post-quantum identity registration is complete on iOS.")).toBeInTheDocument();
    // A team shows with whoever answers for it.
    expect(feature).toHaveTextContent("You expect it of the mobile team (lklimek)");
    expect(within(feature).getByText("At risk")).toBeInTheDocument();
    expect(feature).toHaveTextContent(`By ${day(10)}`);
    // Its date moved: the first one is shown too.
    expect(feature).toHaveTextContent(`First asked for ${day(8)}`);
    expect(feature).toHaveTextContent("1 sub-expectation");
    expect(feature).not.toHaveTextContent("Waits on");

    const waiting = row("E-4");
    expect(within(waiting).getByText("Not agreed yet")).toBeInTheDocument();
    expect(waiting).toHaveTextContent("lklimek expects it of you · Waits on you");
    expect(within(waiting).getByText("Answer overdue")).toBeInTheDocument();
    expect(waiting).not.toHaveTextContent("First asked for");
    // An agent set it in lklimek's name: the row says so in words, and says whose name on hover.
    const mark = within(waiting).getByText("Set by an agent");
    expect(mark).toHaveAttribute("title", "An agent set this in lklimek's name. lklimek may not have seen it before it was sent.");
    // No other row carries the mark.
    expect(screen.getAllByText("Set by an agent")).toHaveLength(1);
    expect(within(feature).queryByText("Set by an agent")).toBeNull();
    expect(within(row("E-5")).queryByText("Answer overdue")).toBeNull();

    expect(within(row("E-7")).getByText("On track")).toBeInTheDocument();
    const late = row("E-3");
    expect(within(late).getByText("Late")).toBeInTheDocument();
    expect(late).toHaveTextContent("shumkov expects it of octo-dev");
    expect(late).toHaveTextContent("2 days late");
  });

  it("should switch to the closed ones", async () => {
    const user = userEvent.setup();
    const { decisions } = await open();
    await user.click(screen.getByRole("button", { name: "Closed" }));
    await waitFor(() => expect(decisions.getState().expectationList).toMatchObject({ show: "closed", loading: false }));
    expect(sections()).toEqual([
      ["You expect 1", ["E-8"]],
      ["Expected of you 1", ["E-6"]],
    ]);
    expect(within(row("E-8")).getByText("Declined")).toBeInTheDocument();
    expect(within(row("E-6")).getByText("Met")).toBeInTheDocument();
    expect(screen.getByText("2 expectations closed")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Closed" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Open" }));
    await waitFor(() => expect(row("E-1")).not.toBeNull());
  });

  it("should open an expectation, and come back to the list from it", async () => {
    const user = userEvent.setup();
    const { app } = await open();
    await user.click(row("E-1"));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-1", back: { kind: "expectations" } });
  });

  it("should open the new-expectation form", async () => {
    const user = userEvent.setup();
    const { decisions } = await open();
    await user.click(screen.getByRole("button", { name: "New expectation" }));
    expect(decisions.getState().dialog).toEqual({ kind: "newExpectation" });
  });

  it("should read the list again when an expectation changes", async () => {
    const { api } = await open();
    // The viewer agrees to E-4 somewhere else: it no longer waits on them.
    await act(async () => {
      await api.moveExpectation("E-4", { version: 1, move: "agree" });
    });
    await waitFor(() =>
      expect(sections()).toEqual([
        ["Waiting on you 1", ["E-5"]],
        ["You expect 1", ["E-1"]],
        ["Expected of you 2", ["E-7", "E-4"]],
        ["Everyone else's 2", ["E-2", "E-3"]],
      ]),
    );
    expect(within(row("E-4")).getByText("On track")).toBeInTheDocument();
  });

  it("should say in one plain line that expectations need the team's service, not in a dialog", async () => {
    await open({ mock: { state: "unreachable" } });
    expect(screen.getByRole("status")).toHaveTextContent(EXPECTATIONS_NEED_SERVICE);
    expect(EXPECTATIONS_NEED_SERVICE).toBe("Expectations need the team's decisions service, which is not connected.");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.querySelector("[data-dl-row]")).toBeNull();
    // There is nothing to file without it.
    expect(screen.queryByRole("button", { name: "New expectation" })).toBeNull();
  });

  it("should say the same when the app is signed out of the service", async () => {
    await open({ mock: { state: "signedOut" } });
    expect(screen.getByRole("status")).toHaveTextContent(EXPECTATIONS_NEED_SERVICE);
  });

  it("should say so calmly when there is none", async () => {
    await open({ mock: { state: "empty" } });
    expect(screen.getByRole("status")).toHaveTextContent("No expectation is open.");
    expect(screen.getByRole("button", { name: "New expectation" })).toBeInTheDocument();
  });

  it("should list the same rows in the phone layout", async () => {
    const { app } = await open({ appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    expect(sections().map((s) => s[0])).toEqual(["Waiting on you 2", "You expect 1", "Expected of you 1", "Everyone else's 2"]);
    expect(within(row("E-3")).getByRole("img", { name: "Serves E-2" })).toBeInTheDocument();
  });
});
