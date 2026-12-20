import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { MOCK_VIEWER } from "../mock/data";
import { ROADMAP_AREA_KEY } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import type { QaCoverageQuery } from "../types";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { Goals } from "./Goals";

const card = (name: string) => screen.getByRole("region", { name });
const epics = (goal: HTMLElement) => within(goal).getByRole("group", { name: /^Epics/ });

async function open(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <Goals />
      <DecisionsDialogs />
    </>,
    options,
  );
  await waitFor(() => expect(rendered.decisions.getState().goals.loaded).toBe(true));
  return { ...rendered, user: userEvent.setup() };
}

/** Opens Goals with every coverage read the screen makes noted. */
async function openCounting(options: Parameters<typeof renderDecisions>[1] = {}) {
  const { api } = await open(options);
  cleanup();
  const reads: QaCoverageQuery[] = [];
  const read = api.qaCoverage.bind(api);
  api.qaCoverage = (query) => {
    reads.push(query);
    return read(query);
  };
  return { ...(await open({ ...options, api })), reads };
}

describe("QA and What's left on Goals", () => {
  it("should give each category's card What's left and Start QA, and No category neither", async () => {
    await open();
    const pqai = card("PQAI");
    expect(await within(pqai).findByRole("button", { name: "Start QA of the category PQAI" })).toBeInTheDocument();
    expect(await within(pqai).findByRole("button", { name: /What's left/ })).toBeInTheDocument();
    const loose = card("No category");
    expect(within(loose).queryByRole("button", { name: /Start QA|What's left/ })).toBeNull();
  });

  it("should read what QA has shown once for the screen, and show each card's line and each epic's", async () => {
    const { reads } = await openCounting();
    const pqai = card("PQAI");
    // The made-up run of everything covers PQAI's epics: core's counts, each check once.
    expect(await within(pqai).findByText(/^QA on a local network:/)).toBeInTheDocument();
    expect(pqai.querySelector(".qa-goal")).toHaveTextContent(/^QA on a local network: \d+ of 2 epics covered, \d+ of \d+ checks passed.*, last run \d+ hours? ago$/);
    // Each open epic row has its own line, from the same read.
    await waitFor(() => expect(within(epics(pqai)).getAllByText(/^QA:$/)).toHaveLength(2));
    // No card or row read on its own: every read was of everything.
    expect(reads.length).toBeGreaterThan(0);
    expect(reads.every((query) => query.epic == null && query.category == null)).toBe(true);
    // The epics in no category have a line too.
    expect(card("No category").querySelector(".qa-goal")).toHaveTextContent(/^QA on a local network:/);
  });

  it("should start QA of a category from its card, with the branch the screen's read suggests", async () => {
    const { user, api } = await open();
    const pqai = card("PQAI");
    await user.click(await within(pqai).findByRole("button", { name: "Start QA of the category PQAI" }));
    const dialog = await screen.findByRole("dialog", { name: "Start QA of PQAI" });
    expect(dialog).toHaveTextContent(`QA of the category PQAI: a computer of ${MOCK_VIEWER}'s`);
    expect(within(dialog).getByRole("textbox", { name: "Branch of dashpay/platform" })).toHaveAttribute("placeholder", "v5.2-dev (suggested from the milestones)");
    await user.click(within(dialog).getByRole("button", { name: "Start QA" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    const [asked] = await api.roadmapRuns({ category: "pqai", kind: "qa" });
    expect(asked?.latest.state.state).toBe("asked");
    // While it waits it says so and asks nothing more.
    const waiting = await within(pqai).findByRole("button", { name: "Start QA of the category PQAI: its QA run is waiting" });
    expect(waiting).toBeDisabled();
    expect(waiting).toHaveTextContent("Start QA · Waiting");
  });

  it("should test everything in the area the drop-down shows, and say which in the confirmation", async () => {
    localStorage.removeItem(ROADMAP_AREA_KEY);
    try {
      const { user, api, reads } = await openCounting();
      expect(await screen.findByRole("button", { name: "Test everything" })).toBeInTheDocument();
      await user.selectOptions(screen.getByRole("combobox", { name: "Area" }), "Mobile");
      const button = await screen.findByRole("button", { name: "Test everything in Mobile" });
      await waitFor(() => expect(reads.some((query) => query.area === "mobile")).toBe(true));
      await user.click(button);
      const dialog = await screen.findByRole("dialog", { name: "QA of every open epic in the Mobile area" });
      await user.click(await within(dialog).findByRole("button", { name: "Test everything in Mobile" }));
      const confirm = await screen.findByRole("dialog", { name: "Test everything in Mobile on a local network" });
      expect(confirm).toHaveTextContent("QA of every open epic in the Mobile area:");
      await user.click(within(confirm).getByRole("button", { name: "Test everything in Mobile" }));
      expect(await within(dialog).findByText(new RegExp(`^Waiting for ${MOCK_VIEWER}'s computer…`))).toBeInTheDocument();
      const everything = await api.roadmapRuns({ about: "everything", kind: "qa" });
      const mobile = everything.find((held) => held.scope.kind === "everything" && held.scope.area === "mobile");
      expect(mobile?.latest.title).toBe("Everything in Mobile");
      expect(mobile?.latest.state.state).toBe("asked");
    } finally {
      localStorage.removeItem(ROADMAP_AREA_KEY);
    }
  });

  it("should show them on a phone too", async () => {
    await open({ appInfo: PHONE });
    expect(await within(card("PQAI")).findByRole("button", { name: "Start QA of the category PQAI" })).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Test everything" })).toBeInTheDocument();
  });
});
