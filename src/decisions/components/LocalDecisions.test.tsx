import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DecisionsError } from "../api";
import { createMockDecisionsApi } from "../mock/mockApi";
import { LOCAL } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";

/** The mock's L-3, and two more: L-4 names L-3, L-5 has wording that may not be public. */
async function threeLocal() {
  const api = createMockDecisionsApi({ latencyMs: 0 });
  const { decision: d } = await api.read("L-3");
  const file = (key: string, question: string, whyItMatters: string) =>
    api.file({ key, thread: null, filing: { ...d, question, whyItMatters, links: [], linkedDecisions: [], visibility: "local" } });
  await file("local-key-4", "Should the notes be written by hand?", "It follows L-3.");
  await file("local-key-5", "Should the audit items be fixed in 5.2?", "They can stall a node.");
  return api;
}

async function open(api: Awaited<ReturnType<typeof threeLocal>>) {
  const rendered = await renderDecisions(<DecisionsArea />, { api, screen: LOCAL });
  await screen.findByRole("list", { name: "Open decisions only on this Mac" });
  return rendered;
}

const readers = (id: string) => screen.getByRole("group", { name: `Who can read ${id} from now on` });
const choose = (user: ReturnType<typeof userEvent.setup>, id: string, name: string) => user.click(within(readers(id)).getByRole("button", { name }));

describe("the decisions only on this Mac", () => {
  it("should choose nothing by itself, and send nothing before it is confirmed", async () => {
    const user = userEvent.setup();
    const api = await threeLocal();
    const change = vi.spyOn(api, "changeType");
    await open(api);
    for (const id of ["L-3", "L-4", "L-5"]) expect(within(readers(id)).getByRole("button", { name: "Stay on this Mac" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Move…" })).toBeDisabled();

    await user.click(screen.getByRole("button", { name: "Set all to restricted" }));
    await choose(user, "L-5", "The whole team");
    await choose(user, "L-3", "Stay on this Mac");
    await user.click(screen.getByRole("button", { name: "Move 2 decisions…" }));
    const dialog = screen.getByRole("dialog", { name: "Move 2 decisions off this Mac?" });
    expect(dialog).toHaveTextContent("It cannot be taken back");
    expect(dialog).toHaveTextContent(/Everyone on the team can readThe answer is posted on the issues and pull requests it blocks\.L-5.*DCG team members, you and whoever filed it can readNever commented on GitHub\.L-4/);
    expect(dialog).not.toHaveTextContent("L-3 ");
    expect(await within(dialog).findByText(/may hold something that is not public: “audit” in the question/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(change).not.toHaveBeenCalled();
    // What was chosen is kept.
    expect(screen.getByRole("button", { name: "Move 2 decisions…" })).toBeEnabled();
  });

  it("should move each to the readers chosen for it, and say where it went", async () => {
    const user = userEvent.setup();
    const api = await threeLocal();
    const { app } = await open(api);
    await choose(user, "L-4", "Restricted");
    expect(await screen.findByText("Its text names L-3, which not all of its new readers can open.")).toBeInTheDocument();
    await choose(user, "L-5", "The whole team");
    await user.click(screen.getByRole("button", { name: "Move 2 decisions…" }));
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Move 2 decisions" }));
    await screen.findByRole("heading", { name: "Moved just now 2" });
    const by = async (id: string) => ((await api.read(id)).decision.status as { by: string }).by;
    const [four, five] = [await by("L-4"), await by("L-5")];
    expect(four).toMatch(/^S-/);
    expect(five).toMatch(/^D-/);
    expect((await api.read("L-3")).decision.status.state).toBe("needsYou");
    expect(screen.queryByRole("group", { name: "Who can read L-4 from now on" })).toBeNull();
    // The result is still there after a look at one of them.
    await user.click(screen.getByRole("button", { name: `Open ${four}` }));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: four, back: LOCAL });
    act(() => app.getState().setDecisionScreen(LOCAL));
    expect(await screen.findByRole("heading", { name: "Moved just now 2" })).toBeInTheDocument();
  });

  it("should go on after one that is refused, and move it on another try", async () => {
    const user = userEvent.setup();
    const api = await threeLocal();
    const change = vi.spyOn(api, "changeType").mockRejectedValueOnce(new DecisionsError({ code: "invalid_input", message: "It names one the team cannot read." }));
    await open(api);
    await choose(user, "L-3", "Restricted");
    await choose(user, "L-4", "Restricted");
    const send = async (n: string) => {
      await user.click(screen.getByRole("button", { name: `Move ${n}…` }));
      await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: `Move ${n}` }));
    };
    await send("2 decisions");
    expect(await screen.findByText(/^Not finished: It names one the team cannot read\./)).toBeInTheDocument();
    await screen.findByRole("heading", { name: "Moved just now 1" });
    expect(change.mock.calls.map(([id]) => id).sort()).toEqual(["L-3", "L-4"]);
    await send("1 decision");
    await screen.findByRole("heading", { name: "Moved just now 2" });
    expect(screen.queryByText(/^Not finished/)).toBeNull();
  });

  it("should stop when the service does not answer, and say what was not tried", async () => {
    const user = userEvent.setup();
    const api = await threeLocal();
    const change = vi.spyOn(api, "changeType").mockRejectedValue(new DecisionsError({ code: "unavailable", message: "The service did not answer." }));
    await open(api);
    await user.click(screen.getByRole("button", { name: "Set all to restricted" }));
    await user.click(screen.getByRole("button", { name: "Move 3 decisions…" }));
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Move 3 decisions" }));
    expect(await screen.findByText(/2 decisions were not tried, and what you chose is kept\./)).toBeInTheDocument();
    expect(change).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.getByRole("button", { name: "Move 3 decisions…" })).toBeEnabled());
  });

  it("should not be offered on a phone", async () => {
    await renderDecisions(<DecisionsArea />, { api: await threeLocal(), screen: LOCAL, appInfo: PHONE });
    expect(screen.getByRole("region", { name: "Needs me" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Only on this Mac" })).toBeNull();
  });

  it("should not move anything while the team's service is away", async () => {
    const user = userEvent.setup();
    await renderDecisions(<DecisionsArea />, { mock: { state: "unreachable" }, screen: LOCAL });
    await screen.findByText(/Moving needs the team's decisions service/);
    await choose(user, "L-3", "Restricted");
    expect(screen.getByRole("button", { name: "Move 1 decision…" })).toBeDisabled();
  });
});
