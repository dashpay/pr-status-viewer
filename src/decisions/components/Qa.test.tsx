import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { MOCK_VIEWER } from "../mock/data";
import { MOCK_RUN_COMPUTER } from "../mock/roadmapRuns";
import { ROADMAP } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { QA_NOT_LOADED } from "./QaLazy";

async function open(id: string, options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <DecisionsArea />
      <DecisionsDialogs />
    </>,
    { screen: { kind: "epic", id, back: ROADMAP }, ...options },
  );
  await screen.findByRole("heading", { level: 2 });
  return { ...rendered, user: userEvent.setup() };
}

async function roadmap(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <DecisionsArea />
      <DecisionsDialogs />
    </>,
    { screen: ROADMAP, ...options },
  );
  await screen.findByRole("region", { name: "Roadmap" });
  return { ...rendered, user: userEvent.setup() };
}

const section = () => screen.findByRole("region", { name: "QA" });

describe("QA on an epic's page", () => {
  it("should confirm what it tests, wait for the asker's computer, then show the epic's line and its checks", async () => {
    const { user, api } = await open("R-5");
    const part = await section();
    // A QA run of everything answered a day ago: the epic's line says what it showed.
    expect(await within(part).findByText(/^QA:/)).toBeInTheDocument();
    await user.click(await within(part).findByRole("button", { name: "Start QA" }));
    const dialog = await screen.findByRole("dialog", { name: "Start QA of R-5" });
    expect(dialog).toHaveTextContent(`QA of R-5: a computer of ${MOCK_VIEWER}'s with “Run QA on this computer” on brings up a local network of dashpay/platform`);
    expect(dialog).toHaveTextContent("It runs with Opus 5.5, can take several hours and costs model time.");
    const branch = within(dialog).getByRole("textbox", { name: "Branch of dashpay/platform" });
    expect(branch).toHaveValue("");
    for (const name of ["Platform test suite", "Swift example app plan", "Kotlin example app plan"]) {
      expect(within(dialog).getByRole("checkbox", { name })).toBeChecked();
    }
    await user.click(within(dialog).getByRole("checkbox", { name: "Kotlin example app plan" }));
    await user.click(within(dialog).getByRole("button", { name: "Start QA" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

    const status = await within(part).findByText(new RegExp(`^Waiting for ${MOCK_VIEWER}'s computer… Tests the Platform test suite and Swift example app plan at the suggested branch\\.$`));
    expect(status.closest(".qa-status")).toHaveTextContent("Waiting");
    expect(within(part).getByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(within(part).queryByRole("button", { name: "Start QA" })).not.toBeInTheDocument();

    // A computer of the viewer's takes it, and its thread reports.
    const runs = await api.roadmapRunsMock();
    const [scope] = await api.roadmapRuns({ epic: "R-5", kind: "qa" });
    await act(async () => {
      await runs.takeRun(scope!.latest.id);
    });
    expect(await within(part).findByText(new RegExp(`^Running on ${MOCK_RUN_COMPUTER} since .+…`))).toBeInTheDocument();
    await act(async () => {
      await runs.answerRun(scope!.latest.id);
    });
    expect(await within(part).findByText(/^\d+ of \d+ passed \(1 failed\) on a local network, just now, at platform 0123456$/)).toBeInTheDocument();
    const table = await within(part).findByRole("table", { name: /^Checks/ });
    // Each verdict in words.
    expect(within(table).getByText("Failed")).toHaveClass("pill");
    expect(within(table).getByText("Passed")).toHaveClass("pill");
    expect(within(table).getByText("Swift plan")).toBeInTheDocument();
    // Only the failures.
    await user.click(within(part).getByRole("checkbox", { name: /^Only failures/ }));
    expect(within(table).queryByText("Passed")).not.toBeInTheDocument();
    expect(within(table).getByText("Failed")).toBeInTheDocument();
    expect(within(part).getByRole("button", { name: "Start QA" })).toBeInTheDocument();
  });

  it("should refuse an empty choice of parts and a branch that is not one before asking", async () => {
    const { user } = await open("R-5");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "Start QA" }));
    const dialog = await screen.findByRole("dialog", { name: "Start QA of R-5" });
    for (const name of ["Platform test suite", "Swift example app plan", "Kotlin example app plan"]) {
      await user.click(within(dialog).getByRole("checkbox", { name }));
    }
    expect(within(dialog).getByText("Choose at least one part to test.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Start QA" })).toBeDisabled();
    await user.click(within(dialog).getByRole("checkbox", { name: "Platform test suite" }));
    await user.type(within(dialog).getByRole("textbox", { name: "Branch of dashpay/platform" }), "--upload-pack=x");
    expect(within(dialog).getByText(/^That is not a branch name/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Start QA" })).toBeDisabled();
  });

  it("should let the person who asked stop a run, and ask again", async () => {
    const { user } = await open("R-5");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "Start QA" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Start QA" }));
    await user.click(await within(part).findByRole("button", { name: "Stop" }));
    expect(await within(part).findByText(`Stopped by ${MOCK_VIEWER}.`)).toBeInTheDocument();
    expect(within(part).getByRole("button", { name: "Start QA" })).toBeInTheDocument();
  });

  it("should offer nothing for a closed epic, and show on the web page and a phone too", async () => {
    await open("R-4");
    const closed = await section();
    await waitFor(() => expect(closed.querySelector(".qa-body")).toBeInTheDocument());
    expect(within(closed).queryByRole("button", { name: "Start QA" })).not.toBeInTheDocument();
  });

  it("should let the web page and a phone ask, for the person's own computer", async () => {
    const { user } = await open("R-5", { mock: { mode: "web" } });
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "Start QA" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Start QA" }));
    expect(await within(part).findByText(new RegExp(`^Waiting for ${MOCK_VIEWER}'s computer…`))).toBeInTheDocument();
    expect(QA_NOT_LOADED).toMatch(/could not be loaded/);
  });

  it("should show on a phone", async () => {
    await open("R-5", { appInfo: PHONE });
    const part = await section();
    expect(await within(part).findByRole("button", { name: "Start QA" })).toBeInTheDocument();
  });
});

describe("QA on the Roadmap", () => {
  it("should open a category's QA from its heading, with each epic's line", async () => {
    const { user } = await roadmap();
    await user.click(await screen.findByRole("button", { name: "QA of the category PQAI" }));
    const dialog = await screen.findByRole("dialog", { name: "QA of PQAI" });
    const byEpic = await within(dialog).findByRole("list", { name: "By epic" });
    expect(within(byEpic).getAllByRole("listitem").length).toBeGreaterThan(0);
    expect(byEpic).toHaveTextContent(/passed( \(.+?\))? on a local network|No check covers this|No network came up|Never run/);
    expect(within(dialog).getByRole("button", { name: "Start QA" })).toBeInTheDocument();
  });

  it("should test everything from the toolbar with the same confirmation", async () => {
    const { user } = await roadmap();
    await user.click(await screen.findByRole("button", { name: "Test everything" }));
    const dialog = await screen.findByRole("dialog", { name: "QA of every open epic" });
    // The QA run of everything the mock made up: asked a day ago, it ran five hours.
    expect(await within(dialog).findByText(/^\d+ of \d+ passed \(.+\), on a local network of 3 nodes, 19 hours ago, at platform 0123456, on This Mac$/)).toBeInTheDocument();
    expect(within(dialog).getByText(/^Made up by the mock:/)).toBeInTheDocument();
    expect(within(dialog).getByRole("table", { name: /^Checks/ })).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Test everything" }));
    const confirm = await screen.findByRole("dialog", { name: "Test everything on a local network" });
    expect(confirm).toHaveTextContent("QA of every open epic:");
    expect(confirm).toHaveTextContent("It runs with Opus 5.5, can take several hours and costs model time.");
    await user.click(within(confirm).getByRole("button", { name: "Test everything" }));
    expect(await within(dialog).findByText(new RegExp(`^Waiting for ${MOCK_VIEWER}'s computer…`))).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByRole("button", { name: /^Test everything/ })).toHaveTextContent("Test everything · Waiting");
  });
});
