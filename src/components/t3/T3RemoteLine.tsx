// The sidebar's line about T3 Code on another computer, shown once one is
// set up: "T3 Code: Studio · Connected". Opens its dialog. On a phone, where
// there is no local T3 Code, the drawer also offers to connect one when none
// is set up (on a desktop that is in the command palette only).
import { useApp } from "../../state/store";
import { useIsPhone } from "../../lib/layout";
import { remoteName, remoteStateLabel } from "../../lib/t3Remote";
import "./T3RemoteDialog.css";

export function T3RemoteLine() {
  const remote = useApp((s) => s.snapshot?.t3Remote ?? null);
  const setOpen = useApp((s) => s.setT3RemoteOpen);
  const isPhone = useIsPhone();
  if (!remote) {
    if (!isPhone) return null;
    return (
      <button type="button" className="t3r-line" onClick={() => setOpen(true)}>
        Connect to T3 Code on another computer
      </button>
    );
  }
  const name = remoteName(remote);
  const state = remoteStateLabel(remote.state);
  return (
    <button
      type="button"
      className="t3r-line"
      title={remote.message ?? `T3 Code on ${name}`}
      onClick={() => setOpen(true)}
    >
      T3 Code: {name} · <span className={`t3r-state ${remote.state}`}>{state}</span>
    </button>
  );
}
