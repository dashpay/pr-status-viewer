import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { makeApi, renderShell } from "../shell/testUtils";
import {
  GITHUB_SIGN_IN_CANCELLED,
  MOCK_GITHUB_USER_CODE,
  MOCK_GITHUB_VERIFICATION_URL,
  type MockApiOptions,
} from "../../mock/mockApi";
import type { Api } from "../../api";
import type { AppInfo } from "../../types";
import { CommandPalette } from "../palette/CommandPalette";
import { codeTimeLeft, formatTimeLeft, isGithubPage, shortUrl } from "./signIn";

const DESKTOP: AppInfo = { platform: "desktop", canRun: true, githubSignIn: true };
const PHONE: AppInfo = { platform: "phone", canRun: false, githubSignIn: true };

const dialog = () => screen.getByRole("dialog", { name: "Sign in with GitHub" });

afterEach(() => {
  vi.restoreAllMocks();
});

function signedOut(options: MockApiOptions = {}, overrides: Partial<Api> = {}) {
  return makeApi({ signedOut: true, appInfo: DESKTOP, ...options }, overrides);
}

/** Renders signed out and opens the dialog from the signed-out screen. */
async function openDialog(user: ReturnType<typeof userEvent.setup>, api: Api) {
  const rendered = await renderShell(api);
  await user.click(await screen.findByRole("button", { name: "Sign in with GitHub" }));
  return { ...rendered, d: dialog() };
}

describe("signed-out screen", () => {
  it("on a desktop, offers Sign in with GitHub first and the GitHub CLI below it", async () => {
    await renderShell(signedOut());
    expect(await screen.findByRole("button", { name: "Sign in with GitHub" })).toBeInTheDocument();
    expect(screen.getByText("gh auth login")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    expect(screen.queryByTestId("table")).toBeNull();
  });

  it("on a phone, offers only Sign in with GitHub, with no terminal instructions", async () => {
    await renderShell(signedOut({ appInfo: PHONE }));
    expect(await screen.findByRole("button", { name: "Sign in with GitHub" })).toBeInTheDocument();
    expect(screen.queryByText("gh auth login")).toBeNull();
    expect(screen.queryByText("GITHUB_TOKEN")).toBeNull();
  });

  it("on a phone without sign-in set up, says so in one sentence", async () => {
    await renderShell(signedOut({ appInfo: { ...PHONE, githubSignIn: false } }));
    expect(await screen.findByText("This build of PR Status has no GitHub sign-in set up.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Sign in with GitHub" })).toBeNull();
    expect(screen.queryByText("gh auth login")).toBeNull();
  });

  it("on a desktop without sign-in set up, explains the GitHub CLI and the token as before", async () => {
    await renderShell(signedOut({ appInfo: { ...DESKTOP, githubSignIn: false } }));
    expect(await screen.findByText("PR Status needs a GitHub token. It finds one in either of two ways:")).toBeInTheDocument();
    expect(screen.getByText("gh auth login")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Sign in with GitHub" })).toBeNull();
  });
});

describe("Sign in with GitHub dialog", () => {
  it("shows the code, the steps and the wait, then closes when approved and the list appears", async () => {
    const user = userEvent.setup();
    const { d, store } = await openDialog(user, signedOut({ githubSignInMs: 60 }));
    expect(await within(d).findByText(MOCK_GITHUB_USER_CODE)).toBeInTheDocument();
    expect(within(d).getByText("Copy the code.")).toBeInTheDocument();
    expect(within(d).getByText(/Open GitHub and paste it\./)).toBeInTheDocument();
    expect(within(d).getByText("Approve PR Status. Then come back here.")).toBeInTheDocument();
    expect(within(d).getByText("github.com/login/device")).toBeInTheDocument();
    expect(within(d).getByText("Waiting for you to approve at GitHub…")).toBeInTheDocument();
    expect(within(d).getByText(/^1[45]:\d\d$/)).toBeInTheDocument();

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByTestId("table")).toBeInTheDocument();
    expect(store.getState().snapshot?.githubAuth).toBe("app");
    expect(store.getState().snapshot?.signInRequired).toBe(false);
  });

  it("opens GitHub's page and copies the code, saying so in words", async () => {
    const user = userEvent.setup();
    const openUrl = vi.fn(async () => undefined);
    const { d } = await openDialog(user, signedOut({ githubSignInMs: 600_000 }, { openUrl }));
    await within(d).findByText(MOCK_GITHUB_USER_CODE);

    await user.click(within(d).getByRole("button", { name: "Copy code" }));
    expect(within(d).getByRole("button", { name: "Copied" })).toBeInTheDocument();
    expect(await navigator.clipboard.readText()).toBe(MOCK_GITHUB_USER_CODE);

    await user.click(within(d).getByRole("button", { name: "Open GitHub" }));
    expect(openUrl).toHaveBeenCalledWith(MOCK_GITHUB_VERIFICATION_URL);
  });

  it("shows why the sign-in failed and starts over with a new code", async () => {
    const user = userEvent.setup();
    const reason = "The code ran out before it was approved. Get a new code and try again.";
    const api = signedOut({ githubSignInMs: 600_000 });
    const realWait = api.githubSignInWait;
    let first = true;
    api.githubSignInWait = () => {
      if (first) {
        first = false;
        return Promise.reject(reason);
      }
      return realWait();
    };
    const start = vi.spyOn(api, "githubSignInStart");
    const { d } = await openDialog(user, api);
    expect(await within(d).findByRole("alert")).toHaveTextContent(reason);
    expect(within(d).queryByText(MOCK_GITHUB_USER_CODE)).toBeNull();

    await user.click(within(d).getByRole("button", { name: "Get a new code" }));
    expect(await within(d).findByText(MOCK_GITHUB_USER_CODE)).toBeInTheDocument();
    expect(within(d).queryByRole("alert")).toBeNull();
    expect(start).toHaveBeenCalledTimes(2);
  });

  it("shows why no code could be had, and tries again", async () => {
    const user = userEvent.setup();
    const reason = "Could not reach GitHub. Check your connection and try again.";
    const api = signedOut({ githubSignInStartError: reason });
    const start = vi.spyOn(api, "githubSignInStart");
    const { d } = await openDialog(user, api);
    expect(await within(d).findByRole("alert")).toHaveTextContent(reason);
    await user.click(within(d).getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(start).toHaveBeenCalledTimes(2));
    expect(await within(d).findByRole("alert")).toHaveTextContent(reason);
  });

  it("cancels the wait without an error when closed", async () => {
    const user = userEvent.setup();
    const api = signedOut({ githubSignInMs: 600_000 });
    const cancel = vi.spyOn(api, "githubSignInCancel");
    const { d, store } = await openDialog(user, api);
    await within(d).findByText(MOCK_GITHUB_USER_CODE);
    await user.click(within(d).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(GITHUB_SIGN_IN_CANCELLED)).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(store.getState().snapshot?.signInRequired).toBe(true);
    // Opening again starts afresh.
    await user.click(screen.getByRole("button", { name: "Sign in with GitHub" }));
    expect(await within(dialog()).findByText(MOCK_GITHUB_USER_CODE)).toBeInTheDocument();
    expect(within(dialog()).queryByRole("alert")).toBeNull();
  });

  it("cancels on Esc too", async () => {
    const user = userEvent.setup();
    const api = signedOut({ githubSignInMs: 600_000 });
    const cancel = vi.spyOn(api, "githubSignInCancel");
    const { d } = await openDialog(user, api);
    await within(d).findByText(MOCK_GITHUB_USER_CODE);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(cancel).toHaveBeenCalledTimes(1);
  });

  it("counts the time left down from the clock, also after the app was away", async () => {
    const user = userEvent.setup();
    const { d } = await openDialog(user, signedOut({ githubSignInMs: 600_000, githubCodeSecs: 120 }));
    await within(d).findByText(MOCK_GITHUB_USER_CODE);
    expect(within(d).getByText("2:00")).toBeInTheDocument();

    // Back from the browser 61 s later: no timer has to have run meanwhile.
    const start = Date.now();
    vi.spyOn(Date, "now").mockReturnValue(start + 61_000);
    act(() => void fireEvent.focus(window));
    expect(within(d).getByText("0:59")).toBeInTheDocument();

    vi.spyOn(Date, "now").mockReturnValue(start + 121_000);
    act(() => void fireEvent.focus(window));
    expect(within(d).getByRole("alert")).toHaveTextContent("This code has run out.");
    expect(within(d).queryByText("Waiting for you to approve at GitHub…")).toBeNull();
    expect(within(d).getByRole("button", { name: "Get a new code" })).toBeInTheDocument();
    expect(within(d).queryByRole("button", { name: "Open GitHub" })).toBeNull();
  });
});

describe("palette entries", () => {
  async function paletteFor(options: MockApiOptions) {
    const rendered = await renderShell(makeApi({ appInfo: DESKTOP, ...options }), { children: <CommandPalette /> });
    // appInfo arrives on its own after start-up.
    await waitFor(() => expect(rendered.store.getState().appInfo).toEqual(options.appInfo ?? DESKTOP));
    act(() => rendered.store.getState().setPaletteOpen(true));
    return rendered;
  }

  it("offers sign out only for a sign-in made in the app, and says what happens", async () => {
    const user = userEvent.setup();
    const { store } = await paletteFor({ githubAuth: "app" });
    expect(screen.queryByRole("option", { name: /Sign in with GitHub/ })).toBeNull();
    await user.click(screen.getByRole("option", { name: /Sign out of GitHub…/ }));
    const d = screen.getByRole("dialog", { name: "Sign out of GitHub?" });
    expect(d).toHaveTextContent("PR Status will go back to the GitHub CLI’s sign-in if there is one.");
    await user.click(within(d).getByRole("button", { name: "Sign out" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(store.getState().snapshot?.signInRequired).toBe(true);
    expect(await screen.findByRole("button", { name: "Sign in with GitHub" })).toBeInTheDocument();
  });

  it("offers sign in, not sign out, while the GitHub CLI's sign-in is used", async () => {
    const user = userEvent.setup();
    const { store } = await paletteFor({ githubAuth: "cli", githubSignInMs: 600_000 });
    expect(screen.queryByRole("option", { name: /Sign out of GitHub/ })).toBeNull();
    await user.click(screen.getByRole("option", { name: /Sign in with GitHub…/ }));
    expect(store.getState().githubSignInOpen).toBe(true);
    expect(await within(dialog()).findByText(MOCK_GITHUB_USER_CODE)).toBeInTheDocument();
  });

  it("offers neither when this build has no sign-in and the token is the environment's", async () => {
    await paletteFor({ githubAuth: "environment", appInfo: { ...DESKTOP, githubSignIn: false } });
    expect(screen.queryByRole("option", { name: /Sign in with GitHub/ })).toBeNull();
    expect(screen.queryByRole("option", { name: /Sign out of GitHub/ })).toBeNull();
  });

  it("on a phone, sign out says the phone forgets the sign-in", async () => {
    const user = userEvent.setup();
    await paletteFor({ githubAuth: "app", appInfo: PHONE });
    await user.click(screen.getByRole("option", { name: /Sign out of GitHub…/ }));
    const d = screen.getByRole("dialog", { name: "Sign out of GitHub?" });
    expect(d).toHaveTextContent("This deletes your GitHub sign-in on this phone.");
    expect(d).not.toHaveTextContent("GitHub CLI");
  });
});

describe("helpers", () => {
  it("counts the time left from the clock and never below zero", () => {
    const now = Date.parse("2026-01-01T12:00:00Z");
    expect(codeTimeLeft("2026-01-01T12:15:00Z", now)).toBe(900_000);
    expect(codeTimeLeft("2026-01-01T11:00:00Z", now)).toBe(0);
    expect(codeTimeLeft("not a time", now)).toBe(0);
    expect(formatTimeLeft(900_000)).toBe("15:00");
    expect(formatTimeLeft(59_001)).toBe("1:00");
    expect(formatTimeLeft(500)).toBe("0:01");
    expect(formatTimeLeft(0)).toBe("0:00");
  });

  it("opens only pages on https://github.com/", () => {
    expect(isGithubPage("https://github.com/login/device")).toBe(true);
    expect(isGithubPage("http://github.com/login/device")).toBe(false);
    expect(isGithubPage("https://github.com.example.org/login/device")).toBe(false);
    expect(isGithubPage("javascript:alert(1)")).toBe(false);
    expect(shortUrl("https://github.com/login/device")).toBe("github.com/login/device");
  });
});
