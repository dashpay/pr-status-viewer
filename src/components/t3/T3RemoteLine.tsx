// The sidebar's line about T3 Code on another computer, shown once one is
// set up: "T3 Code: Studio · Connected". Opens its dialog.
import { useApp } from "../../state/store";
import { remoteName, remoteStateLabel } from "../../lib/t3Remote";
import "./T3RemoteDialog.css";

export function T3RemoteLine() {
  const remote = useApp((s) => s.snapshot?.t3Remote ?? null);
  const setOpen = useApp((s) => s.setT3RemoteOpen);
  if (!remote) return null;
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
