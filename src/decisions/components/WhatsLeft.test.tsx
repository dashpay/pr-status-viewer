import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { MOCK_VIEWER } from "../mock/data";
import { MOCK_RUN_COMPUTER } from "../mock/roadmapRuns";
import { ROADMAP } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { WHATS_LEFT_NOT_LOADED } from "./WhatsLeftLazy";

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

const section = () => screen.findByRole("region", { name: "What's left" });

describe("What's left on an epic's page", () => {
  it("should ask, say whose computer it waits for, then show the answer with what each line is about", async () => {
    const { user, api, app } = await open("R-5");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "What's left?" }));
    const status = await within(part).findByText(`Waiting for ${MOCK_VIEWER}'s computer…`);
    expect(status.closest(".wl-status")).toHaveTextContent("Waiting");
    // The person who asked may stop it.
    expect(within(part).getByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(within(part).queryByRole("button", { name: "Ask again" })).not.toBeInTheDocument();

    // A computer of the viewer's takes it, and its thread answers.
    const runs = await api.roadmapRunsMock();
    const [scope] = await api.roadmapRuns({ epic: "R-5" });
    await act(async () => {
      await runs.takeRun(scope.latest.id);
    });
    expect(await within(part).findByText(new RegExp(`^Running on ${MOCK_RUN_COMPUTER} since .+…$`))).toBeInTheDocument();
    await act(async () => {
      await runs.answerRun(scope.latest.id);
    });
    expect(await within(part).findByText(/^Made up by the mock:/)).toBeInTheDocument();
    for (const name of ["Done", "Left", "Not on the list"]) expect(within(part).getByRole("heading", { level: 4, name: new RegExp(`^${name}`) })).toBeInTheDocument();
    // An issue or a pull request opens on GitHub.
    const link = within(part).getAllByRole("link").find((a) => a.textContent === "dashpay/platform#7300")!;
    expect(link).toHaveAttribute("href", "https://github.com/dashpay/platform/issues/7300");
    // Who asked, when it answered, the computer and the commit.
    expect(part.querySelector(".wl-meta")).toHaveTextContent(new RegExp(`^Asked by ${MOCK_VIEWER} · answered .+ · on ${MOCK_RUN_COMPUTER} · read at dashpay/platform@0123456$`));
    // Asked again: a new run waits, and the last answer stays beside it.
    await user.click(within(part).getByRole("button", { name: "Ask again" }));
    expect(await within(part).findByText(`Waiting for ${MOCK_VIEWER}'s computer…`)).toBeInTheDocument();
    expect(within(part).getByText("The last answer:")).toBeInTheDocument();
    // An epic named on a line opens its page.
    await user.click(within(part).getAllByRole("button", { name: "Epic R-5" })[0]);
    expect(app.getState().decisionScreen).toMatchObject({ kind: "epic", id: "R-5" });
  });

  it("should open a decision a line is about in the app", async () => {
    const { user, api, app } = await open("R-1");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "What's left?" }));
    const runs = await api.roadmapRunsMock();
    const [scope] = await api.roadmapRuns({ epic: "R-1" });
    await act(async () => {
      await runs.takeRun(scope.latest.id);
      await runs.answerRun(scope.latest.id);
    });
    const decision = await within(part).findAllByRole("button", { name: /^Decision D-/ });
    await user.click(decision[0]);
    expect(app.getState().decisionScreen).toMatchObject({ kind: "decision" });
  });

  it("should let the viewer ask their own when another person's run waits", async () => {
    const { user, api } = await open("R-5");
    const part = await section();
    const runs = await api.roadmapRunsMock();
    await act(async () => {
      await runs.askAs("ana", { kind: "whatsLeft", scope: { kind: "epic", epic: "R-5" } });
    });
    // Ana's run waits for her computer; it is hers to stop, not the viewer's.
    expect(await within(part).findByText("Waiting for ana's computer…")).toBeInTheDocument();
    expect(within(part).queryByRole("button", { name: "Stop" })).not.toBeInTheDocument();
    await user.click(within(part).getByRole("button", { name: "Ask again" }));
    expect(await within(part).findByText(`Waiting for ${MOCK_VIEWER}'s computer…`)).toBeInTheDocument();
    expect(within(part).getByRole("button", { name: "Stop" })).toBeInTheDocument();
  });

  it("should stop a run that waits and offer to ask again", async () => {
    const { user } = await open("R-5");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "What's left?" }));
    await user.click(await within(part).findByRole("button", { name: "Stop" }));
    expect(await within(part).findByText(`Stopped by ${MOCK_VIEWER}.`)).toBeInTheDocument();
    expect(within(part).getByRole("button", { name: "Ask again" })).toBeInTheDocument();
  });

  it("should show the failure sentence and let the person ask again", async () => {
    const { user, api } = await open("R-5");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "What's left?" }));
    const runs = await api.roadmapRunsMock();
    const [scope] = await api.roadmapRuns({ epic: "R-5" });
    await act(async () => {
      await runs.takeRun(scope.latest.id);
      await runs.failTheRun(scope.latest.id, "The \"What's left?\" thread failed: it ran out of time.");
    });
    expect(await within(part).findByText("The \"What's left?\" thread failed: it ran out of time.")).toBeInTheDocument();
    expect(within(part).getByText("Failed")).toHaveClass("pill");
    expect(within(part).getByRole("button", { name: "Ask again" })).toBeInTheDocument();
  });

  it("should say why an epic about no repository cannot be asked about, and offer nothing for a closed one", async () => {
    const { user } = await open("R-6");
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "What's left?" }));
    expect(await within(part).findByRole("alert")).toHaveTextContent("R-6 is about no repository, so there is nothing for the thread to read. Set the project of the epic first.");
  });

  it("should ask nothing of a closed epic", async () => {
    await open("R-4");
    const part = await section();
    await waitFor(() => expect(part.querySelector(".wl-body")).toBeInTheDocument());
    expect(within(part).queryByRole("button", { name: "What's left?" })).not.toBeInTheDocument();
  });

  it("should let the web page ask, for the person's own computer to answer", async () => {
    const { user } = await open("R-5", { mock: { mode: "web" } });
    const part = await section();
    await user.click(await within(part).findByRole("button", { name: "What's left?" }));
    expect(await within(part).findByText(`Waiting for ${MOCK_VIEWER}'s computer…`)).toBeInTheDocument();
  });

  it("should show on a phone too", async () => {
    await open("R-5", { appInfo: PHONE });
    const part = await section();
    expect(await within(part).findByRole("button", { name: "What's left?" })).toBeInTheDocument();
    expect(WHATS_LEFT_NOT_LOADED).toMatch(/could not be loaded/);
  });
});

describe("What's left on the Roadmap", () => {
  async function roadmap() {
    const rendered = await renderDecisions(
      <>
        <DecisionsArea />
        <DecisionsDialogs />
      </>,
      { screen: ROADMAP },
    );
    await screen.findByRole("region", { name: "Roadmap" });
    return { ...rendered, user: userEvent.setup() };
  }

  it("should open a category's last answer in a dialog from its heading", async () => {
    const { user } = await roadmap();
    const button = await screen.findByRole("button", { name: "What's left in the category PQAI, answered" });
    await user.click(button);
    const dialog = await screen.findByRole("dialog", { name: "What's left in PQAI" });
    expect(await within(dialog).findByText(/^Made up by the mock:/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Ask again" })).toBeInTheDocument();
  });

  it("should ask from a heading with no answer, and say why at once when it cannot", async () => {
    const { user } = await roadmap();
    await user.click(await screen.findByRole("button", { name: "What's left? in the category Wallets" }));
    const dialog = await screen.findByRole("dialog", { name: "What's left in Wallets" });
    // Wallets has one open epic, about no repository: the register says so,
    // and the one click that opened the dialog shows it.
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("None of the open epics of wallets has a project. Set the project of an epic first.");
  });

  it("should ask from a heading with no answer and show the run waiting", async () => {
    const { user } = await roadmap();
    await user.click(await screen.findByRole("button", { name: "What's left? in the category Core platform" }));
    const dialog = await screen.findByRole("dialog", { name: "What's left in Core platform" });
    expect(await within(dialog).findByText(`Waiting for ${MOCK_VIEWER}'s computer…`)).toBeInTheDocument();
    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
    // The heading says so too.
    expect(await screen.findByRole("button", { name: "What's left in the category Core platform, waiting" })).toBeInTheDocument();
  });
});
