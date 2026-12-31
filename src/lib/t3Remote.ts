// Words for T3 Code on another computer: its name, its state, and the
// command palette entry that opens its dialog.
import type { Config, T3Remote } from "../types";
import { parseTime } from "./format";

const STATE_LABEL: Record<T3Remote["state"], string> = {
  connected: "Connected",
  signInNeeded: "Sign in needed",
  unreachable: "Unreachable",
  failed: "Failed",
};

/** "Connected", "Sign in needed", "Unreachable" or "Failed". */
export function remoteStateLabel(state: T3Remote["state"]): string {
  return STATE_LABEL[state] ?? "Failed";
}

/** What the computer calls itself, else the host of its address. */
export function remoteName(remote: Pick<T3Remote, "label" | "url">): string {
  if (remote.label?.trim()) return remote.label.trim();
  try {
    return new URL(remote.url).host;
  } catch {
    return remote.url;
  }
}

/** The sidebar line: "T3 Code: Studio · Connected". */
export function remoteSidebarText(remote: T3Remote): string {
  return `T3 Code: ${remoteName(remote)} · ${remoteStateLabel(remote.state)}`;
}

/** The palette entry, by whether an address is set. */
export function remotePaletteLabel(config: Pick<Config, "t3RemoteUrl"> | null): string {
  return config?.t3RemoteUrl ? "T3 Code on another computer…" : "Connect to T3 Code on another computer…";
}

/** "Signed in until 6 Jan 2027", or null when the date is unknown. */
export function signedInUntil(expiresAt: string | null, locale?: string): string | null {
  const t = parseTime(expiresAt);
  if (t == null) return null;
  const date = new Date(t).toLocaleDateString(locale, { day: "numeric", month: "short", year: "numeric" });
  return `Signed in until ${date}`;
}

/** What to choose on T3 Code's approval page, said while the approval is pending. On a phone only Read-only is kept, and the page opens in a sign-in sheet inside the app. */
export const APPROVE_HINT =
  "Approve PR Status in your browser. Choose Read-only to only read its threads, or Supervised, Auto-accept edits or Auto to also let PR Status start a thread there when you task an agent. The level you choose is the most such a thread may do. A Full access sign-in is not kept.";
export const APPROVE_HINT_PHONE = "Approve PR Status in the sign-in sheet, and choose Read-only.";

/** What the sign-in lets PR Status do there, in words. */
export function remoteAccessText(remote: Pick<T3Remote, "canStart">): string {
  return remote.canStart ? "It can read threads and start one when you task an agent." : "It only reads threads.";
}

/** How to get a sign-in that can start threads, said beside a read-only one on a desktop. */
export const START_ACCESS_HINT = "To let PR Status start threads there, sign in again and choose Supervised, Auto-accept edits or Auto.";

/** Where to revoke PR Status by hand, said after connecting and on disconnect. */
export const REVOKE_HINT = "You can also remove PR Status in that T3 Code's Settings → Sharing & access.";
