import { describe, expect, it } from "vitest";
import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { makeApi, renderShell } from "../shell/testUtils";
import { T3_SIGN_IN_CANCELLED } from "../../mock/mockApi";
import { MOCK_T3_REMOTE_URL, mockT3Remote } from "../../mock/snapshot";
import { APPROVE_HINT, APPROVE_HINT_PHONE, START_ACCESS_HINT, remoteAccessText, remotePaletteLabel, remoteSidebarText, signedInUntil } from "../../lib/t3Remote";
import type { T3Remote } from "../../types";
import { CommandPalette } from "../palette/CommandPalette";

const dialog = () => screen.getByRole("dialog", { name: "T3 Code on another computer" });

function remote(patch: Partial<T3Remote>): T3Remote {
  return { ...mockT3Remote(), ...patch };
}

async function openFromSidebar(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: /^T3 Code: / }));
  return dialog();
}

describe("sidebar line", () => {
  it("names the computer and its state, and opens the dialog", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell();
    const line = screen.getByRole("button", { name: "T3 Code: Studio · Connected" });
    expect(line).toHaveTextContent("T3 Code: Studio · Connected");
    await user.click(line);
    expect(store.getState().t3RemoteOpen).toBe(true);
    expect(within(dialog()).getByText("Studio")).toBeInTheDocument();
  });

  it("is absent when no other computer is set up", async () => {
    await renderShell(makeApi({ t3Remote: null }));
    expect(screen.queryByRole("button", { name: /^T3 Code: / })).toBeNull();
  });

  it("names the host when the computer has no label, and says every state in words", async () => {
    for (const [state, word] of [
      ["signInNeeded", "Sign in needed"],
      ["unreachable", "Unreachable"],
      ["failed", "Failed"],
    ] as const) {
      expect(remoteSidebarText(remote({ label: null, state }))).toBe(`T3 Code: studio.example.ts.net · ${word}`);
    }
  });
});

describe("palette entry", () => {
  it("offers to connect when none is set, and opens the dialog when one is", async () => {
    expect(remotePaletteLabel({ t3RemoteUrl: null })).toBe("Connect to T3 Code on another computer…");
    expect(remotePaletteLabel({ t3RemoteUrl: MOCK_T3_REMOTE_URL })).toBe("T3 Code on another computer…");

    const user = userEvent.setup();
    const { store } = await renderShell(makeApi({ t3Remote: null }), {
      children: <CommandPalette />,
    });
    act(() => store.getState().setPaletteOpen(true));
    await user.click(screen.getByRole("option", { name: /Connect to T3 Code on another computer…/ }));
    expect(store.getState().paletteOpen).toBe(false);
    expect(within(dialog()).getByLabelText("Address")).toHaveFocus();
  });

  it("reads T3 Code on another computer… once one is set", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell(makeApi(), { children: <CommandPalette /> });
    act(() => store.getState().setPaletteOpen(true));
    await user.click(screen.getByRole("option", { name: /^T3 Code on another computer…/ }));
    expect(within(dialog()).getByText("Connected")).toBeInTheDocument();
  });
});

describe("T3 Code on another computer dialog", () => {
  it("connects: address, waiting for approval, then signed in", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell(makeApi({ t3Remote: null, t3SignInMs: 30 }));
    act(() => store.getState().setT3RemoteOpen(true));
    const d = dialog();
    expect(within(d).getByText("The address you use to reach it: T3 Connect, Tailscale or your local network")).toBeInTheDocument();
    await user.type(within(d).getByLabelText("Address"), "https://Studio.example.ts.net/mcp");
    await user.click(within(d).getByRole("button", { name: "Connect" }));
    // On a desktop the approval can also be for starting threads, and the dialog says which levels are kept.
    expect(await within(d).findByText(APPROVE_HINT)).toBeInTheDocument();
    expect(APPROVE_HINT).toContain("Choose Read-only to only read its threads, or Supervised, Auto-accept edits or Auto to also let PR Status start a thread there");
    expect(APPROVE_HINT).toContain("A Full access sign-in is not kept.");
    expect(within(d).getByText("Waiting for approval")).toBeInTheDocument();
    expect(within(d).getByRole("button", { name: "Cancel" })).toBeInTheDocument();

    await waitFor(() => expect(within(d).getByText("Connected")).toBeInTheDocument());
    expect(store.getState().config?.t3RemoteUrl).toBe("https://studio.example.ts.net");
    expect(within(d).getByText(/^Signed in until /)).toBeInTheDocument();
    expect(within(d).getByText("https://studio.example.ts.net")).toBeInTheDocument();
    expect(within(d).getByRole("button", { name: "Disconnect" })).toBeInTheDocument();
    expect(within(d).getByText(/Settings → Sharing & access/)).toBeInTheDocument();
    // The sidebar follows.
    expect(screen.getByRole("button", { name: "T3 Code: Studio · Connected" })).toBeInTheDocument();
  });

  it("cancels a pending sign-in without an error", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell(makeApi({ t3Remote: null, t3SignInMs: 60_000 }));
    act(() => store.getState().setT3RemoteOpen(true));
    const d = dialog();
    await user.type(within(d).getByLabelText("Address"), "https://studio.example.ts.net");
    await user.click(within(d).getByRole("button", { name: "Connect" }));
    await user.click(await within(d).findByRole("button", { name: "Cancel" }));
    expect(await within(d).findByLabelText("Address")).toBeInTheDocument();
    expect(within(d).queryByRole("alert")).toBeNull();
    expect(screen.queryByText(T3_SIGN_IN_CANCELLED)).toBeNull();
    expect(store.getState().config?.t3RemoteUrl ?? null).toBeNull();
  });

  it("shows why a sign-in was refused", async () => {
    const user = userEvent.setup();
    const refusal = "PR Status does not keep a Full access sign-in. Connect again and choose Read-only, or Supervised, Auto-accept edits or Auto to let it start threads there.";
    const { store } = await renderShell(makeApi({ t3Remote: null, t3SignInMs: 0, t3SignInError: refusal }));
    act(() => store.getState().setT3RemoteOpen(true));
    const d = dialog();
    await user.type(within(d).getByLabelText("Address"), "https://studio.example.ts.net");
    await user.click(within(d).getByRole("button", { name: "Connect" }));
    expect(await within(d).findByRole("alert")).toHaveTextContent(refusal);
    expect(store.getState().config?.t3RemoteUrl ?? null).toBeNull();
  });

  it("asks for an address before connecting, and refuses http:// on the open internet", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell(makeApi({ t3Remote: null, t3SignInMs: 0 }));
    act(() => store.getState().setT3RemoteOpen(true));
    const d = dialog();
    await user.click(within(d).getByRole("button", { name: "Connect" }));
    expect(within(d).getByRole("alert")).toHaveTextContent("Enter the address of T3 Code on the other computer.");
    await user.type(within(d).getByLabelText("Address"), "http://example.com");
    await user.click(within(d).getByRole("button", { name: "Connect" }));
    expect(await within(d).findByRole("alert")).toHaveTextContent(/Use https:\/\/ for this address/);
  });

  it("disconnects and says where else to revoke", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell();
    const d = await openFromSidebar(user);
    await user.click(within(d).getByRole("button", { name: "Disconnect" }));
    expect(await within(d).findByRole("status")).toHaveTextContent(
      "Disconnected. You can also remove PR Status in that T3 Code's Settings → Sharing & access.",
    );
    expect(within(d).getByLabelText("Address")).toBeInTheDocument();
    expect(store.getState().config?.t3RemoteUrl).toBeNull();
    expect(screen.queryByRole("button", { name: /^T3 Code: / })).toBeNull();
  });

  it("says that a read-only sign-in only reads, and how to get one that can start threads", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell(makeApi({ t3Remote: remote({ canStart: false }), t3SignInMs: 0, t3SignInCanStart: true }));
    const d = await openFromSidebar(user);
    expect(within(d).getByText("It only reads threads.")).toBeInTheDocument();
    expect(within(d).getByText(START_ACCESS_HINT)).toBeInTheDocument();
    expect(START_ACCESS_HINT).toBe("To let PR Status start threads there, sign in again and choose Supervised, Auto-accept edits or Auto.");
    // A new approval is how the level is changed.
    await user.click(within(d).getByRole("button", { name: "Sign in again" }));
    await waitFor(() => expect(within(d).getByText("It can read threads and start one when you task an agent.")).toBeInTheDocument());
    expect(store.getState().snapshot?.t3Remote?.canStart).toBe(true);
    expect(within(d).queryByText(START_ACCESS_HINT)).toBeNull();
    expect(remoteAccessText({ canStart: true })).toBe("It can read threads and start one when you task an agent.");
    // A snapshot from an older backend says nothing: it only reads.
    expect(remoteAccessText({})).toBe("It only reads threads.");
  });

  it("keeps to read-only on a phone", async () => {
    const user = userEvent.setup();
    const { store } = await renderShell(makeApi({ t3Remote: null, t3SignInMs: 30, appInfo: { platform: "phone", canRun: false, githubSignIn: false } }));
    await waitFor(() => expect(store.getState().appInfo.platform).toBe("phone"));
    act(() => store.getState().setT3RemoteOpen(true));
    const d = dialog();
    expect(d).toHaveAccessibleDescription("PR Status reads which threads work on your pull requests there. It signs in with read-only access.");
    await user.type(within(d).getByLabelText("Address"), "https://studio.example.ts.net");
    await user.click(within(d).getByRole("button", { name: "Connect" }));
    expect(await within(d).findByText(APPROVE_HINT_PHONE)).toBeInTheDocument();
    expect(APPROVE_HINT_PHONE).toBe("Approve PR Status in the sign-in sheet, and choose Read-only.");
    await waitFor(() => expect(within(d).getByText("Connected")).toBeInTheDocument());
    expect(within(d).getByText("It only reads threads.")).toBeInTheDocument();
    // Nothing on a phone starts a thread, so nothing offers the wider level.
    expect(within(d).queryByText(START_ACCESS_HINT)).toBeNull();
    expect(within(d).queryByRole("button", { name: "Sign in again" })).toBeNull();
  });

  it("offers to sign in again when the sign-in has ended", async () => {
    const user = userEvent.setup();
    const message = "The sign-in has ended. Sign in again.";
    const { store } = await renderShell(
      makeApi({ t3Remote: remote({ state: "signInNeeded", message }), t3SignInMs: 0 }),
    );
    const d = await openFromSidebar(user);
    expect(within(d).getByText("Sign in needed")).toBeInTheDocument();
    expect(within(d).getByText(message)).toBeInTheDocument();
    await user.click(within(d).getByRole("button", { name: "Sign in again" }));
    await waitFor(() => expect(within(d).getByText("Connected")).toBeInTheDocument());
    expect(store.getState().snapshot?.t3Remote?.state).toBe("connected");
  });

  it("says the next sync tries again when it is unreachable or failed", async () => {
    for (const [state, word] of [
      ["unreachable", "Unreachable"],
      ["failed", "Failed"],
    ] as const) {
      const user = userEvent.setup();
      const message = state === "unreachable" ? "It did not answer." : "It answered in a way PR Status does not understand.";
      await renderShell(makeApi({ t3Remote: remote({ state, message }) }));
      const d = await openFromSidebar(user);
      expect(within(d).getByText(word)).toBeInTheDocument();
      expect(within(d).getByText(message)).toBeInTheDocument();
      expect(within(d).getByText("The next sync tries again.")).toBeInTheDocument();
      expect(within(d).queryByRole("button", { name: "Sign in again" })).toBeNull();
      cleanup();
    }
  });
});

describe("signedInUntil", () => {
  it("writes the date, or nothing when unknown", () => {
    expect(signedInUntil("2027-01-06T12:00:00Z", "en-GB")).toBe("Signed in until 6 Jan 2027");
    expect(signedInUntil(null)).toBeNull();
  });
});
