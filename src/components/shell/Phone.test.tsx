// The phone layout: the layout attribute, the drawer, the tab bar, cards and
// the detail screen, the palette from the top bar, and nothing from run/ when
// the build cannot run. The desktop layout must not change.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Api } from "../../api";
import type { AppInfo } from "../../types";
import { createAppStore, StoreProvider } from "../../state/store";
import { PrTable } from "../table/PrTable";
import { CommandPalette } from "../palette/CommandPalette";
import { Shell } from "./Shell";
import { makeApi } from "./testUtils";

const PHONE: AppInfo = { platform: "phone", canRun: false, githubSignIn: false };
const DESKTOP: AppInfo = { platform: "desktop", canRun: true, githubSignIn: false };

/** The whole app (as App.tsx composes it) on a mock backend that says it is `appInfo`. */
async function renderApp(appInfo: AppInfo, api: Api = makeApi({ appInfo })) {
  const store = createAppStore(api);
  const view = render(
    <StoreProvider store={store}>
      <Shell>
        <PrTable />
      </Shell>
      <CommandPalette />
    </StoreProvider>,
  );
  await act(async () => {
    await store.getState().init();
  });
  await waitFor(() => expect(store.getState().appInfo).toEqual(appInfo));
  return { store, api, ...view };
}

const layout = () => document.documentElement.getAttribute("data-layout");
const drawer = () => screen.queryByRole("dialog", { name: "Views and projects" });
const card = (text: RegExp) => screen.getByText(text).closest<HTMLElement>("[data-pr-row]") as HTMLElement;

describe("layout attribute", () => {
  it("is phone while the backend says phone, and goes away on unmount", async () => {
    const { unmount } = await renderApp(PHONE);
    expect(layout()).toBe("phone");
    unmount();
    expect(layout()).toBeNull();
  });

  it("is absent on a desktop, whatever the window width", async () => {
    const width = window.innerWidth;
    window.innerWidth = 390;
    try {
      await renderApp(DESKTOP);
      expect(layout()).toBeNull();
    } finally {
      window.innerWidth = width;
    }
  });

  it("follows appInfo when it changes", async () => {
    const { store } = await renderApp(DESKTOP);
    act(() => store.setState({ appInfo: PHONE }));
    expect(layout()).toBe("phone");
    act(() => store.setState({ appInfo: DESKTOP }));
    expect(layout()).toBeNull();
  });
});

describe("phone frame", () => {
  it("shows a top bar, a tab bar and no desktop sidebar or header", async () => {
    await renderApp(PHONE);
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Mine");
    expect(screen.getByRole("navigation", { name: "Views" })).toBeInTheDocument();
    expect(screen.queryByRole("complementary", { name: "Views and projects" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Quick filter/ })).not.toBeInTheDocument();
    // The drawer is mounted but closed: hidden from assistive technology.
    expect(drawer()).not.toBeInTheDocument();
  });

  it("switches views from the tab bar", async () => {
    const user = userEvent.setup();
    const { store } = await renderApp(PHONE);
    const tabs = screen.getByRole("navigation", { name: "Views" });
    await user.click(within(tabs).getByRole("button", { name: /^Following/ }));
    expect(store.getState().view).toEqual({ kind: "following" });
    expect(within(tabs).getByRole("button", { name: /^Following/ })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Following");
  });
});

describe("drawer", () => {
  it("opens from the top bar and closes with its close button", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    const opener = screen.getByRole("button", { name: "Views and projects" });
    expect(opener).toHaveAttribute("aria-expanded", "false");
    await user.click(opener);
    expect(drawer()).toBeInTheDocument();
    expect(opener).toHaveAttribute("aria-expanded", "true");
    await user.click(within(drawer()!).getByRole("button", { name: "Close" }));
    expect(drawer()).not.toBeInTheDocument();
    expect(opener).toHaveFocus();
  });

  it("offers to connect T3 Code on another computer when none is set up, on a phone only", async () => {
    const user = userEvent.setup();
    const { store } = await renderApp(PHONE, makeApi({ appInfo: PHONE, t3Remote: null }));
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    await user.click(within(drawer()!).getByRole("button", { name: "Connect to T3 Code on another computer" }));
    expect(store.getState().t3RemoteOpen).toBe(true);
  });

  it("shows a set-up computer's line instead of the offer", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    expect(within(drawer()!).getByRole("button", { name: /^T3 Code: / })).toBeInTheDocument();
    expect(within(drawer()!).queryByRole("button", { name: /^Connect to T3 Code/ })).not.toBeInTheDocument();
  });

  it("closes on a tap outside it and on Esc", async () => {
    const user = userEvent.setup();
    const { container } = await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    await user.click(container.querySelector(".phone-scrim") as HTMLElement);
    expect(drawer()).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    await user.keyboard("{Escape}");
    expect(drawer()).not.toBeInTheDocument();
  });

  it("closes when a view is chosen in it", async () => {
    const user = userEvent.setup();
    const { store } = await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    await user.click(within(drawer()!).getByRole("button", { name: /^dashpay\/dips/ }));
    expect(store.getState().view).toEqual({ kind: "project", repo: "dashpay/dips" });
    expect(drawer()).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("dashpay/dips");
  });

  it("shows everyone's pull requests from the drawer", async () => {
    const user = userEvent.setup();
    const { store } = await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    const people = within(drawer()!).getByRole("navigation", { name: "People" });
    await user.click(within(people).getByRole("button", { name: /^All/ }));
    expect(store.getState().view).toEqual({ kind: "all" });
    expect(drawer()).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("All");
  });

  it("lists tracked people and offers to track someone", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    const people = within(drawer()!).getByRole("navigation", { name: "People" });
    await user.click(within(people).getByRole("button", { name: "+ Track contributor" }));
    expect(drawer()).not.toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Track contributor" })).toBeInTheDocument();
  });
});

describe("cards and the detail screen", () => {
  it("lists cards, not table rows, and a tap opens the detail as a screen", async () => {
    const user = userEvent.setup();
    const { store } = await renderApp(PHONE);
    const c = card(/prove the state before and after/);
    expect(c).toHaveClass("pr-card");
    expect(c).not.toHaveAttribute("aria-expanded");
    await user.click(c);
    const screenEl = screen.getByRole("dialog", { name: /prove the state before and after/ });
    expect(store.getState().expandedId).toBe(c.dataset.prRow);
    expect(within(screenEl).getByRole("region", { name: /Details for #/ })).toBeInTheDocument();
    expect(within(screenEl).getByRole("button", { name: "Open on GitHub" })).toBeInTheDocument();
    expect(within(screenEl).getByRole("button", { name: "Back" })).toHaveFocus();
  });

  it("goes back to the list at the same scroll position", async () => {
    const user = userEvent.setup();
    const { store, container } = await renderApp(PHONE);
    const scroller = container.querySelector(".pr-table__scroll") as HTMLElement;
    scroller.scrollTop = 240;
    const c = card(/prove the state before and after/);
    await user.click(c);
    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(store.getState().expandedId).toBeNull();
    // The list was never unmounted: the same element, still scrolled.
    expect(container.querySelector(".pr-table__scroll")).toBe(scroller);
    expect(scroller.scrollTop).toBe(240);
    expect(card(/prove the state before and after/)).toBe(c);
    expect(c).toHaveFocus();
  });

  it("Esc on the detail screen goes back too", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    await user.click(card(/prove the state before and after/));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("names on the card what the desktop shows only as a tooltip or an icon", async () => {
    await renderApp(PHONE);
    const c = card(/pass contested index text values/);
    expect(c).toHaveTextContent("Conflicts");
    expect(c).toHaveTextContent("Needs you");
  });
});

/** A one-finger drag on `el` from (x0, y0) to (x1, y1). */
function drag(el: HTMLElement, [x0, y0]: [number, number], [x1, y1]: [number, number]) {
  fireEvent.touchStart(el, { touches: [{ clientX: x0, clientY: y0 }] });
  for (let i = 1; i <= 4; i++) {
    const x = x0 + ((x1 - x0) * i) / 4;
    const y = y0 + ((y1 - y0) * i) / 4;
    fireEvent.touchMove(el, { touches: [{ clientX: x, clientY: y }] });
  }
  fireEvent.touchEnd(el, { touches: [] });
}

describe("gestures", () => {
  it("pulling the list down from its top starts a sync", async () => {
    const api = makeApi({ appInfo: PHONE });
    const refresh = vi.spyOn(api, "refresh");
    const { container } = await renderApp(PHONE, api);
    const scroller = container.querySelector(".pr-table__scroll") as HTMLElement;
    drag(scroller, [200, 100], [200, 320]);
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole("status", { name: "" })).toHaveTextContent("Syncing…");
  });

  it("a short pull, a sideways drag or a pull while scrolled down does not", async () => {
    const api = makeApi({ appInfo: PHONE });
    const refresh = vi.spyOn(api, "refresh");
    const { container } = await renderApp(PHONE, api);
    const scroller = container.querySelector(".pr-table__scroll") as HTMLElement;
    drag(scroller, [200, 100], [200, 160]);
    drag(scroller, [100, 100], [380, 160]);
    scroller.scrollTop = 300;
    drag(scroller, [200, 100], [200, 400]);
    expect(refresh).not.toHaveBeenCalled();
  });

  it("swiping from the left edge of the detail screen goes back", async () => {
    const user = userEvent.setup();
    const { store } = await renderApp(PHONE);
    await user.click(card(/prove the state before and after/));
    const detail = screen.getByRole("dialog", { name: /prove the state before and after/ });
    Object.defineProperty(detail, "clientWidth", { value: 390 });
    drag(detail, [5, 300], [250, 310]);
    expect(store.getState().expandedId).toBeNull();
  });

  it("a swipe that starts away from the edge leaves the detail screen open", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    await user.click(card(/prove the state before and after/));
    const detail = screen.getByRole("dialog", { name: /prove the state before and after/ });
    Object.defineProperty(detail, "clientWidth", { value: 390 });
    drag(detail, [120, 300], [380, 310]);
    expect(screen.getByRole("dialog", { name: /prove the state before and after/ })).toBeInTheDocument();
  });
});

describe("command palette", () => {
  it("opens from the top bar as a sheet with a Cancel button", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Search and commands" }));
    const palette = screen.getByRole("dialog", { name: "Go to a pull request or command" });
    // The field is not focused on open, so the keyboard does not cover the list.
    expect(within(palette).getByRole("combobox")).not.toHaveFocus();
    expect(within(palette).getByRole("option", { name: /Go to Following/ })).toBeInTheDocument();
    await user.click(within(palette).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog", { name: "Go to a pull request or command" })).not.toBeInTheDocument();
  });

  it("opens a pull request's detail screen from the list", async () => {
    const user = userEvent.setup();
    await renderApp(PHONE);
    await user.click(screen.getByRole("button", { name: "Search and commands" }));
    await user.click(screen.getByRole("option", { name: /prove the state before and after/ }));
    expect(screen.getByRole("dialog", { name: /prove the state before and after/ })).toBeInTheDocument();
  });
});

describe("when the build cannot run example apps", () => {
  function spiedApi(appInfo: AppInfo) {
    const api = makeApi({ appInfo });
    const runTargets = vi.spyOn(api, "runTargets");
    const runJob = vi.spyOn(api, "runJob");
    const runLog = vi.spyOn(api, "runLog");
    return { api, calls: () => runTargets.mock.calls.length + runJob.mock.calls.length + runLog.mock.calls.length };
  }

  it("asks nothing about running at start-up, and offers no run or clone anywhere (phone)", async () => {
    const user = userEvent.setup();
    const { api, calls } = spiedApi(PHONE);
    await renderApp(PHONE, api);
    await act(async () => {});
    expect(calls()).toBe(0);

    await user.click(card(/prove the state before and after/));
    expect(screen.queryByRole("button", { name: /^Run on/ })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Back" }));

    await user.click(screen.getByRole("button", { name: "Views and projects" }));
    await user.click(within(drawer()!).getByRole("button", { name: "Actions for dashpay/platform" }));
    const menu = screen.getByRole("menu", { name: "Actions for dashpay/platform" });
    expect(within(menu).queryByRole("menuitem", { name: /Local clone/ })).not.toBeInTheDocument();
    expect(within(menu).getByRole("menuitem", { name: /Browse open PRs/ })).toBeInTheDocument();
  });

  it("keys on canRun, not the layout: a desktop that cannot run shows no run parts either", async () => {
    const user = userEvent.setup();
    const info: AppInfo = { ...DESKTOP, canRun: false };
    const { api, calls } = spiedApi(info);
    const { store } = await renderApp(info, api);
    await act(async () => {});
    expect(calls()).toBe(0);
    expect(layout()).toBeNull();
    // A run that somehow exists still shows no status or panel.
    act(() =>
      store.setState({
        runJob: {
          jobId: 1,
          prId: "dashpay/platform#6038",
          platform: "ios",
          deviceName: "iPhone",
          sourceKind: "prHead",
          sha: null,
          state: "running",
          steps: [],
          startedAt: new Date().toISOString(),
          finishedAt: null,
          error: null,
          logPath: null,
        },
        runPanelOpen: true,
      }),
    );
    expect(document.querySelector(".run-status, .run-panel")).toBeNull();
    await user.click(card(/prove the state before and after/));
    expect(screen.queryByRole("button", { name: /^Run on/ })).not.toBeInTheDocument();
  });

  it("still asks on a desktop that can run", async () => {
    const { api, calls } = spiedApi(DESKTOP);
    await renderApp(DESKTOP, api);
    await waitFor(() => expect(calls()).toBe(3));
  });
});

describe("desktop layout", () => {
  it("is unchanged: sidebar, header, rows that open in place", async () => {
    const user = userEvent.setup();
    const { container } = await renderApp(DESKTOP);
    expect(container.querySelector(".shell")).not.toBeNull();
    expect(container.querySelector(".phone-shell")).toBeNull();
    expect(screen.getByRole("complementary", { name: "Views and projects" })).toBeInTheDocument();
    expect(container.querySelector(".phone-tabs, .phone-bar")).toBeNull();
    expect(screen.getByRole("button", { name: /Quick filter/ })).toBeInTheDocument();
    const row = card(/prove the state before and after/);
    expect(row).toHaveClass("pr-row");
    await user.click(row);
    expect(row).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("region", { name: /Details for #/ })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });
});
