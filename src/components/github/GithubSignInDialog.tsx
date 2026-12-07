// "Sign in with GitHub" through GitHub's device flow: the app shows a short
// code, the user opens github.com in a browser, types it and approves, and
// the app picks the sign-in up by itself. The app never sees a token here.
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { errorMessage, useApp } from "../../state/store";
import type { GithubSignIn } from "../../types";
import { Dialog } from "../ui/Dialog";
import { codeTimeLeft, formatTimeLeft, isGithubPage, shortUrl, useClock } from "./signIn";
import "./GithubSignInDialog.css";

type Phase =
  | { kind: "starting" }
  | { kind: "waiting"; signIn: GithubSignIn }
  /** `githubSignInStart` failed: nothing is in progress. */
  | { kind: "startFailed"; message: string }
  /** `githubSignInWait` failed: the code ran out, the user refused, ... */
  | { kind: "failed"; message: string };

type Copy = "idle" | "copied" | "failed";

export function GithubSignInDialog({ onClose }: { onClose(): void }) {
  const start = useApp((s) => s.githubSignInStart);
  const wait = useApp((s) => s.githubSignInWait);
  const cancel = useApp((s) => s.githubSignInCancel);
  const openUrl = useApp((s) => s.openUrl);

  const [phase, setPhase] = useState<Phase>({ kind: "starting" });
  const [copy, setCopy] = useState<Copy>("idle");
  const [openError, setOpenError] = useState<string | null>(null);
  const [now, tick] = useClock();
  const copyButton = useRef<HTMLButtonElement>(null);
  const primary = useRef<HTMLButtonElement>(null);
  const labelId = useId();

  // Each start is one attempt; answers to an older one are ignored. `pending`
  // is true while the backend may be waiting on this dialog's behalf.
  const attempt = useRef(0);
  const pending = useRef(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const begin = useCallback(async () => {
    const mine = ++attempt.current;
    const current = () => attempt.current === mine;
    pending.current = true;
    setPhase({ kind: "starting" });
    setCopy("idle");
    setOpenError(null);
    let signIn: GithubSignIn;
    try {
      signIn = await start();
    } catch (e) {
      if (!current()) return;
      pending.current = false;
      setPhase({ kind: "startFailed", message: errorMessage(e) });
      return;
    }
    if (!current()) return;
    tick();
    setPhase({ kind: "waiting", signIn });
    try {
      await wait();
    } catch (e) {
      // A cancel, or a newer attempt replacing this one, is not an error.
      if (!current()) return;
      pending.current = false;
      setPhase({ kind: "failed", message: errorMessage(e) });
      return;
    }
    if (!current()) return;
    pending.current = false;
    // Signed in: the snapshot follows by itself.
    onCloseRef.current();
  }, [start, wait, tick]);

  // Start on open; stop waiting when the dialog goes away for any reason.
  useEffect(() => {
    void begin();
    return () => {
      attempt.current++;
      if (pending.current) {
        pending.current = false;
        void cancel();
      }
    };
  }, [begin, cancel]);

  const waitingFor = phase.kind === "waiting" ? phase.signIn : null;
  const code = waitingFor?.userCode;
  // Once the code arrives, put focus where the steps begin.
  useEffect(() => {
    if (code && copyButton.current && copyButton.current.closest("[role=dialog]")?.contains(document.activeElement)) {
      copyButton.current.focus();
    }
  }, [code]);
  // After a failure, focus the way forward.
  useEffect(() => {
    if (phase.kind === "failed" || phase.kind === "startFailed") primary.current?.focus();
  }, [phase.kind]);

  // "Copied" goes back to "Copy code" after a moment.
  useEffect(() => {
    if (copy !== "copied") return;
    const id = setTimeout(() => setCopy("idle"), 2500);
    return () => clearTimeout(id);
  }, [copy]);

  const close = () => {
    attempt.current++;
    if (pending.current) {
      pending.current = false;
      void cancel();
    }
    onClose();
  };

  const copyCode = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopy("copied");
    } catch {
      setCopy("failed");
    }
  };

  const openGithub = async (url: string) => {
    setOpenError(null);
    if (!isGithubPage(url)) {
      setOpenError("GitHub sent an address that is not on github.com, so PR Status will not open it.");
      return;
    }
    try {
      await openUrl(url);
    } catch (e) {
      setOpenError(errorMessage(e));
    }
  };

  const left = waitingFor ? codeTimeLeft(waitingFor.expiresAt, now) : 0;
  const expired = waitingFor !== null && left <= 0;

  let body;
  let actions;
  if (phase.kind === "starting") {
    body = (
      <div className="dialog-body ghs-body" aria-busy="true">
        <p className="ghs-status" role="status">
          Asking GitHub for a code…
        </p>
      </div>
    );
    actions = (
      <button type="button" className="btn" onClick={close}>
        Cancel
      </button>
    );
  } else if (phase.kind === "startFailed" || phase.kind === "failed") {
    body = (
      <div className="dialog-body ghs-body">
        <p className="dialog-error ghs-error selectable" role="alert">
          {phase.message}
        </p>
      </div>
    );
    actions = (
      <>
        <button type="button" className="btn" onClick={close}>
          Close
        </button>
        <button ref={primary} type="button" className="btn primary" onClick={() => void begin()}>
          {phase.kind === "failed" ? "Get a new code" : "Try again"}
        </button>
      </>
    );
  } else {
    const signIn = phase.signIn;
    body = (
      <div className="dialog-body ghs-body">
        <p className="dialog-label ghs-label" id={labelId}>
          Your code
        </p>
        <div className="ghs-code-row" role="group" aria-labelledby={labelId}>
          <p className={`ghs-code mono selectable${expired ? " expired" : ""}`}>{signIn.userCode}</p>
          <button
            ref={copyButton}
            type="button"
            className="btn ghs-copy"
            disabled={expired}
            onClick={() => void copyCode(signIn.userCode)}
          >
            {copy === "copied" ? "Copied" : "Copy code"}
          </button>
        </div>
        <p className="sr-only" role="status">
          {copy === "copied" ? "Code copied" : ""}
        </p>
        {copy === "failed" && <p className="dim ghs-small">Could not copy. Select the code and copy it.</p>}

        <ol className="ghs-steps">
          <li>Copy the code.</li>
          <li>
            Open GitHub and paste it.{" "}
            <span className="dim mono ghs-url selectable">{shortUrl(signIn.verificationUrl)}</span>
          </li>
          <li>Approve PR Status. Then come back here.</li>
        </ol>

        {expired ? (
          <p className="ghs-status" role="alert">
            <strong>This code has run out.</strong> Get a new code to try again.
          </p>
        ) : (
          <p className="ghs-status">
            <span role="status">Waiting for you to approve at GitHub…</span>{" "}
            <span className="dim ghs-left">
              The code works for <span className="ghs-time">{formatTimeLeft(left)}</span> more.
            </span>
          </p>
        )}
        {openError && (
          <p className="dialog-error" role="alert">
            {openError}
          </p>
        )}
      </div>
    );
    actions = (
      <>
        <button type="button" className="btn" onClick={close}>
          Cancel
        </button>
        {expired ? (
          <button type="button" className="btn primary" onClick={() => void begin()}>
            Get a new code
          </button>
        ) : (
          <button type="button" className="btn primary" onClick={() => void openGithub(signIn.verificationUrl)}>
            Open GitHub
          </button>
        )}
      </>
    );
  }

  return (
    <Dialog title="Sign in with GitHub" onClose={close}>
      {body}
      <div className="dialog-actions ghs-actions">{actions}</div>
    </Dialog>
  );
}
