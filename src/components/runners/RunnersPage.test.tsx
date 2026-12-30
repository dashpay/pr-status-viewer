// The Runners view: its sidebar entry, what it shows for each kind of
// sign-in, opening a job, refreshing, the palette command and the phone.
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Api } from "../../api";
import type { Runners } from "../../types";
import { createAppStore, StoreProvider } from "../../state/store";
import { mockRunners, MOCK_RUNNERS_ERROR, MOCK_RUNNERS_FAILED } from "../../mock/runners";
import { makeApi, renderShell } from "../shell/testUtils";
import { CommandPalette } from "../palette/CommandPalette";

const api = (runners: Runners | null = mockRunners(), overrides: Partial<Api> = {}) =>
  makeApi({ runners }, { refreshRunners: vi.fn(async () => undefined), openUrl: vi.fn(async () => undefined), ...overrides });

const nav = () =>
  within(screen.getByRole("complementary", { name: "Views and projects" })).queryByRole("button", { name: /^Runners/ });

async function openRunners(a: Api = api()) {
  const r = await renderShell(a);
  act(() => r.store.getState().setView({ kind: "runners" }));
  await screen.findByRole("button", { name: "Refresh runners" });
  return r;
}

const section = (name: RegExp) => screen.getByRole("region", { name });

describe("the sidebar entry", () => {
  it("counts the waiting jobs and opens the view in place of the table", async () => {
    const user = userEvent.setup();
    await renderShell(api());
    expect(nav()).toHaveTextContent("Runners3 waiting");
    await user.click(nav()!);
    expect(nav()).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("main", { name: "Runners" })).toBeInTheDocument();
    expect(screen.queryByTestId("table")).not.toBeInTheDocument();
    expect(await screen.findByRole("region", { name: /Queues by label/ })).toBeInTheDocument();
  });

  it("is not there when the projects use no self-hosted runner", async () => {
    await renderShell(api(mockRunners("empty")));
    expect(nav()).not.toBeInTheDocument();
  });

  it("is not there before the first read, unless the view is open", async () => {
    const { store } = await renderShell(api(null));
    expect(nav()).not.toBeInTheDocument();
    act(() => store.getState().setView({ kind: "runners" }));
    expect(nav()).toBeInTheDocument();
    expect(await screen.findByText("The runners show here after the first read.")).toBeInTheDocument();
  });
});

describe("what jobs show", () => {
  it("shows each label's queue, the longest wait first", async () => {
    await openRunners();
    const rows = within(section(/Queues by label/)).getAllByRole("listitem");
    expect(rows).toHaveLength(4);
    expect(rows[0]).toHaveTextContent("orchard-heavy");
    expect(rows[0]).toHaveTextContent("2 waiting, longest 34 min");
    expect(rows[0]).toHaveTextContent("Waited 23 min, median of 14 jobs in the last hour");
    expect(screen.getByText(/^3 workflow runs were not read yet/)).toBeInTheDocument();
  });

  it("lists the jobs, and opens one on GitHub", async () => {
    const user = userEvent.setup();
    const a = api();
    await openRunners(a);
    const waiting = within(section(/Waiting for a runner/)).getAllByRole("button");
    expect(waiting).toHaveLength(3);
    expect(waiting[0]).toHaveTextContent("Waiting 34 min, long");
    expect(within(section(/^Running/)).getAllByRole("button")[0]).toHaveTextContent("on north-light-4f2a9c");
    await user.click(waiting[0]);
    expect(a.openUrl).toHaveBeenCalledWith(expect.stringMatching(/^https:\/\/github\.com\/dashpay\/platform\/actions\/runs\//));
  });

  it("says that a runner without a job is unknown, and asks nothing of the person", async () => {
    await openRunners();
    const seen = section(/Runners seen in jobs/);
    expect(seen).toHaveTextContent("one with no job now is unknown, not offline");
    expect(seen).toHaveTextContent("GitHub does not list the registered runners for your sign-in");
    expect(within(seen).getByText("south-light").closest("li")).toHaveTextContent("Unknown now, last job seen 9 min ago");
    expect(within(seen).queryByText(/^(Offline|Idle)/)).not.toBeInTheDocument();
    // Not an error, and no word of a wider token.
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/admin:org|gh auth|scope/);
  });

  it("says why the last read failed, and keeps what was read", async () => {
    await openRunners(api(mockRunners("error")));
    expect(screen.getByText(MOCK_RUNNERS_ERROR)).toBeInTheDocument();
    expect(section(/Waiting for a runner/)).toBeInTheDocument();
  });
});

describe("the registered runners", () => {
  it("are shown in place of the machines when GitHub lists them", async () => {
    await openRunners(api(mockRunners("listed")));
    const org = section(/Registered runners of dashpay/);
    expect(org).toHaveTextContent("5 busy, 2 idle, 2 offline");
    expect(within(org).getByRole("heading", { name: /north-light 3/ })).toBeInTheDocument();
    expect(within(org).getByText("gpu-box").closest("li")).toHaveTextContent("Offline");
    expect(within(org).getByText("north-light-4f2a9c").closest("li")).toHaveTextContent("Unit tests (ledger)");
    expect(screen.queryByRole("region", { name: /Runners seen in jobs/ })).not.toBeInTheDocument();
  });

  it("say so when they could not be read this time, beside what jobs show", async () => {
    await openRunners(api(mockRunners("failed")));
    expect(section(/Registered runners of dashpay/)).toHaveTextContent(MOCK_RUNNERS_FAILED);
    expect(section(/Runners seen in jobs/)).toBeInTheDocument();
  });
});

describe("reading them again", () => {
  it("happens when the view opens, from its button and with a sync, not from a PR view", async () => {
    const user = userEvent.setup();
    const a = api();
    const { store } = await renderShell(a);
    await act(() => store.getState().refresh());
    expect(a.refreshRunners).not.toHaveBeenCalled();
    act(() => store.getState().setView({ kind: "runners" }));
    await waitFor(() => expect(a.refreshRunners).toHaveBeenCalledTimes(1));
    await user.click(await screen.findByRole("button", { name: "Refresh runners" }));
    expect(a.refreshRunners).toHaveBeenCalledTimes(2);
    expect(screen.getByText("Reading…")).toBeInTheDocument();
    await act(() => store.getState().refresh());
    expect(a.refreshRunners).toHaveBeenCalledTimes(3);
  });

  it("shows when the new read landed", async () => {
    const user = userEvent.setup();
    await openRunners(makeApi());
    await user.click(screen.getByRole("button", { name: "Refresh runners" }));
    await waitFor(() => expect(screen.queryByText("Reading…")).not.toBeInTheDocument());
    expect(screen.getByText(/^Read /)).toBeInTheDocument();
  });

  it("says why it was refused", async () => {
    await openRunners(makeApi({ refreshRunnersError: "The backend is busy." }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not read the runners: The backend is busy.");
  });
});

it("opens from the command palette", async () => {
  const user = userEvent.setup();
  const store = createAppStore(api());
  render(
    <StoreProvider store={store}>
      <CommandPalette />
    </StoreProvider>,
  );
  await act(async () => void (await store.getState().init()));
  act(() => store.getState().setPaletteOpen(true));
  await user.click(await screen.findByText("Go to Runners"));
  expect(store.getState().view).toEqual({ kind: "runners" });
});

it("shows on a phone, with its entry in the drawer", async () => {
  const phone = { platform: "phone", canRun: false, githubSignIn: false } as const;
  const { store } = await renderShell(makeApi({ appInfo: phone }));
  await waitFor(() => expect(document.documentElement).toHaveAttribute("data-layout", "phone"));
  act(() => store.getState().setView({ kind: "runners" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Runners");
  expect(await screen.findByRole("region", { name: /Runners seen in jobs/ })).toBeInTheDocument();
  expect(within(document.getElementById("phone-drawer")!).getByText("Runners")).toBeInTheDocument();
});
