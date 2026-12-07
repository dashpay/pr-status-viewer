// "Sign out of GitHub": deletes the sign-in made in this app, after saying
// what happens next. Offered only while that sign-in is the one in use.
import { useState } from "react";
import { errorMessage, useApp } from "../../state/store";
import { Dialog } from "../ui/Dialog";
import { signOutEffect } from "./signIn";
import "./GithubSignOutDialog.css";

export function GithubSignOutDialog({ onClose }: { onClose(): void }) {
  const platform = useApp((s) => s.appInfo.platform);
  const signOut = useApp((s) => s.githubSignOut);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const confirm = async () => {
    setBusy(true);
    setError(null);
    try {
      await signOut();
      onClose();
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };

  return (
    <Dialog title="Sign out of GitHub?" size="sm" onClose={onClose}>
      <div className="dialog-body gho-body">
        <p>{signOutEffect(platform)}</p>
        <p className="dim gho-hint">To remove its access at GitHub too, go to Settings → Applications on github.com.</p>
        {error && (
          <p className="dialog-error" role="alert">
            {error}
          </p>
        )}
      </div>
      <div className="dialog-actions gho-actions">
        <button type="button" className="btn" onClick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={busy}
          aria-busy={busy || undefined}
          onClick={() => void confirm()}
        >
          {busy ? "Signing out…" : "Sign out"}
        </button>
      </div>
    </Dialog>
  );
}
