// T3 Code on another computer: connect to it, see how reading it goes, sign
// in again, or disconnect. The approval happens in the user's browser, on
// that T3 Code's own page, where they pick the access level: Read-only, or a
// level that also lets PR Status start a thread there when they task an agent
// (desktop only; a phone keeps Read-only alone). The dialog says which the
// sign-in is, and offers to sign in again to change it.
import { useId, useRef, useState, type FormEvent } from "react";
import { errorMessage, useApp } from "../../state/store";
import type { T3Remote } from "../../types";
import {
  APPROVE_HINT,
  APPROVE_HINT_PHONE,
  REVOKE_HINT,
  START_ACCESS_HINT,
  remoteAccessText,
  remoteName,
  remoteStateLabel,
  signedInUntil,
} from "../../lib/t3Remote";
import { useIsPhone } from "../../lib/layout";
import { Dialog } from "../ui/Dialog";
import "./T3RemoteDialog.css";

export function T3RemoteDialog({ onClose }: { onClose(): void }) {
  const configured = useApp((s) => s.config?.t3RemoteUrl ?? null);
  const remote = useApp((s) => s.snapshot?.t3Remote ?? null);
  const connect = useApp((s) => s.t3RemoteConnect);
  const cancel = useApp((s) => s.t3RemoteCancel);
  const disconnect = useApp((s) => s.t3RemoteDisconnect);
  const isPhone = useIsPhone();

  const [address, setAddress] = useState("");
  /** The address being signed in to, while the browser approval is pending. */
  const [waitingFor, setWaitingFor] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [disconnected, setDisconnected] = useState(false);
  const cancelled = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const fieldId = useId();
  const hintId = useId();
  const errorId = useId();
  const formId = useId();

  const signIn = async (url: string) => {
    cancelled.current = false;
    setError(null);
    setDisconnected(false);
    setWaitingFor(url);
    try {
      await connect(url);
      setAddress("");
    } catch (e) {
      if (!cancelled.current) setError(errorMessage(e));
    } finally {
      setWaitingFor(null);
    }
  };

  const stopWaiting = () => {
    cancelled.current = true;
    void cancel();
  };

  const close = () => {
    if (waitingFor) stopWaiting();
    onClose();
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!address.trim()) {
      setError("Enter the address of T3 Code on the other computer.");
      input.current?.focus();
      return;
    }
    void signIn(address.trim());
  };

  const doDisconnect = async () => {
    setBusy(true);
    setError(null);
    try {
      await disconnect();
      setDisconnected(true);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  // The snapshot may lag the config for a moment, or come from an older backend.
  const shown: T3Remote | null = configured
    ? remote && remote.url === configured
      ? remote
      : { url: configured, label: null, state: "unreachable", expiresAt: null, message: "Not read yet. It is read with each sync." }
    : null;

  const errorLine = error && (
    <p id={errorId} className="dialog-error" role="alert">
      {error}
    </p>
  );

  let body;
  if (waitingFor) {
    body = (
      <div className="dialog-body t3r-body" aria-live="polite">
        <p className="t3r-status">
          <span className="t3r-state waiting">Waiting for approval</span>
        </p>
        <p>{isPhone ? APPROVE_HINT_PHONE : APPROVE_HINT}</p>
        <p className="dim t3r-address mono">{waitingFor}</p>
      </div>
    );
  } else if (!shown) {
    body = (
      <form className="dialog-body t3r-body" onSubmit={submit} id={formId}>
        {disconnected && (
          <p className="t3r-note" role="status">
            Disconnected. {REVOKE_HINT}
          </p>
        )}
        <label className="dialog-label" htmlFor={fieldId}>
          Address
        </label>
        <input
          ref={input}
          id={fieldId}
          className="input mono"
          placeholder="https://my-mac.example.ts.net"
          autoComplete="off"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          value={address}
          onChange={(e) => {
            setAddress(e.target.value);
            if (error) setError(null);
          }}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? `${hintId} ${errorId}` : hintId}
        />
        <p id={hintId} className="dim t3r-hint">
          The address you use to reach it: T3 Connect, Tailscale or your local network
        </p>
        {errorLine}
      </form>
    );
  } else {
    const until = signedInUntil(shown.expiresAt);
    body = (
      <div className="dialog-body t3r-body">
        <p className="t3r-status">
          <span className="t3r-name">{remoteName(shown)}</span>
          <span className={`t3r-state ${shown.state}`}>{remoteStateLabel(shown.state)}</span>
        </p>
        <p className="dim t3r-address mono">{shown.url}</p>
        {shown.state === "connected" && until && <p>{until}</p>}
        {shown.state === "connected" && <p>{remoteAccessText(shown)}</p>}
        {shown.state === "connected" && !shown.canStart && !isPhone && <p className="dim t3r-hint">{START_ACCESS_HINT}</p>}
        {shown.state !== "connected" && shown.message && <p>{shown.message}</p>}
        {(shown.state === "unreachable" || shown.state === "failed") && (
          <p className="dim">The next sync tries again.</p>
        )}
        {shown.state === "connected" && <p className="dim t3r-hint">{REVOKE_HINT}</p>}
        {errorLine}
      </div>
    );
  }

  let actions;
  if (waitingFor) {
    actions = (
      <button type="button" className="btn" onClick={stopWaiting}>
        Cancel
      </button>
    );
  } else if (!shown) {
    actions = (
      <>
        <button type="button" className="btn" onClick={close}>
          Close
        </button>
        <button type="submit" form={formId} className="btn primary">
          Connect
        </button>
      </>
    );
  } else {
    actions = (
      <>
        <button type="button" className="btn" onClick={() => void doDisconnect()} disabled={busy} aria-busy={busy || undefined}>
          {busy ? "Disconnecting…" : "Disconnect"}
        </button>
        {shown.state === "signInNeeded" ? (
          <button type="button" className="btn primary" onClick={() => void signIn(shown.url)}>
            Sign in again
          </button>
        ) : (
          <>
            {/* A new approval is how the access level is changed. */}
            {shown.state === "connected" && !isPhone && (
              <button type="button" className="btn" onClick={() => void signIn(shown.url)} disabled={busy}>
                Sign in again
              </button>
            )}
            <button type="button" className="btn primary" onClick={close}>
              Done
            </button>
          </>
        )}
      </>
    );
  }

  return (
    <Dialog
      title="T3 Code on another computer"
      description={
        isPhone
          ? "PR Status reads which threads work on your pull requests there. It signs in with read-only access."
          : "PR Status reads which threads work on your pull requests there. With a sign-in you approve for it, it can also start a thread there when you task an agent."
      }
      onClose={close}
      initialFocus={shown || waitingFor ? undefined : input}
    >
      {body}
      <div className="dialog-actions">{actions}</div>
    </Dialog>
  );
}
