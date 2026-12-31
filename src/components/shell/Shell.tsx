// The window frame: sidebar on the left; header and main area on the right.
// Decides what the main area shows (loading, errors, sign-in, no projects,
// or `children`, the PR table, with the run progress panel docked under it;
// the Runners view shows its own page instead)
// and owns the project dialogs and the app-level keyboard shortcuts.
// On a phone (lib/layout.ts) the frame is PhoneShell instead: a top bar,
// the sidebar as a drawer and a tab bar; the dialogs are the same. Run parts
// (the panel, local clone) show only when the build can run example apps.
import { lazy, Suspense, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useApp } from "../../state/store";
import type { Unsubscribe } from "../../api";
import type { View } from "../../lib/select";
import { AddProjectDialog } from "../projects/AddProjectDialog";
import { FollowPicker } from "../projects/FollowPicker";
import { RemoveProjectDialog } from "../projects/RemoveProjectDialog";
import { CloneDialog } from "../run/CloneDialog";
import { RunPanel } from "../run/RunPanel";
import { T3RemoteDialog } from "../t3/T3RemoteDialog";
import { GithubSignInDialog } from "../github/GithubSignInDialog";
import {
  GithubErrorBanner,
  LoadErrorState,
  NoProjectsState,
  SignedOutState,
  TableSkeleton,
} from "../states/States";
import { Header } from "./Header";
import { Sidebar } from "./Sidebar";
import { PhoneShell } from "./PhoneShell";
import { focusIsBusy, hasMod } from "../../lib/keys";
import { useCanRun, useIsPhone, useLayoutAttribute } from "../../lib/layout";
import { devParam } from "../../mock/devParams";
import "./Shell.css";

/** A chunk of its own, so the app's main chunk stays small. */
const RunnersPage = lazy(() => import("../runners/RunnersPage").then((m) => ({ default: m.RunnersPage })));

type OpenDialog =
  | { kind: "add" }
  | { kind: "browse"; repo: string }
  | { kind: "remove"; repo: string }
  | { kind: "clone"; repo: string }
  | null;

const VIEW_KEYS: Record<string, View> = {
  "1": { kind: "mine" },
  "2": { kind: "following" },
  "3": { kind: "needsMe" },
};

export function Shell({ children }: { children: ReactNode }) {
  useLayoutAttribute();
  const isPhone = useIsPhone();
  const canRun = useCanRun();
  const snapshot = useApp((s) => s.snapshot);
  const config = useApp((s) => s.config);
  const loading = useApp((s) => s.loading);
  const loadError = useApp((s) => s.loadError);
  const refresh = useApp((s) => s.refresh);
  const init = useApp((s) => s.init);
  const setView = useApp((s) => s.setView);
  const t3RemoteOpen = useApp((s) => s.t3RemoteOpen);
  const setT3RemoteOpen = useApp((s) => s.setT3RemoteOpen);
  const closeT3Remote = useCallback(() => setT3RemoteOpen(false), [setT3RemoteOpen]);
  const githubSignInOpen = useApp((s) => s.githubSignInOpen);
  const setGithubSignInOpen = useApp((s) => s.setGithubSignInOpen);
  const closeGithubSignIn = useCallback(() => setGithubSignInOpen(false), [setGithubSignInOpen]);
  // The Decisions area shows whatever GitHub's state: it has its own.
  const decisionsOpen = useApp((s) => s.decisionScreen != null);
  const runnersOpen = useApp((s) => s.view.kind === "runners" && s.decisionScreen == null);

  const [dialog, setDialog] = useState<OpenDialog>(null);
  const closeDialog = useCallback(() => setDialog(null), []);
  const openAdd = useCallback(() => setDialog({ kind: "add" }), []);
  // The header's run status: where focus goes when the run panel hides itself.
  const runStatusRef = useRef<HTMLButtonElement>(null);

  // A retry after a failed first load re-runs init (the config never
  // arrived); keep its subscriptions so they can be released.
  const retrySubs = useRef<Unsubscribe | null>(null);
  useEffect(() => () => retrySubs.current?.(), []);
  const retryLoad = useCallback(async () => {
    if (config) return refresh();
    retrySubs.current?.();
    retrySubs.current = await init();
  }, [config, refresh, init]);

  // Dev aid: `?view=runners` opens the Runners view at start-up in a browser.
  useEffect(() => {
    if (devParam("view") === "runners") setView({ kind: "runners" });
  }, [setView]);

  useShortcuts({
    refresh: () => void refresh(),
    addProject: openAdd,
    setView,
    dialogOpen: dialog !== null || t3RemoteOpen || githubSignInOpen,
  });

  let main: ReactNode;
  let banner: ReactNode = null;
  if (decisionsOpen) {
    main = children;
  } else if (!snapshot && loadError && !loading) {
    main = <LoadErrorState error={loadError} onRetry={retryLoad} />;
  } else if (!snapshot) {
    main = <TableSkeleton />;
  } else if (snapshot.signInRequired) {
    main = <SignedOutState error={snapshot.github.error} onRetry={refresh} />;
  } else if (config && config.projects.length === 0) {
    main = <NoProjectsState onAdd={openAdd} />;
  } else {
    main = runnersOpen ? (
      <Suspense fallback={<TableSkeleton />}>
        <RunnersPage />
      </Suspense>
    ) : (
      children
    );
    if (!snapshot.github.ok) {
      banner = (
        <GithubErrorBanner
          error={snapshot.github.error}
          lastSuccessAt={snapshot.github.lastSuccessAt}
          onRetry={refresh}
        />
      );
    }
  }

  const onBrowse = (repo: string) => setDialog({ kind: "browse", repo });
  const onRemove = (repo: string) => setDialog({ kind: "remove", repo });
  // No local clone to set where nothing can be run.
  const onClone = canRun ? (repo: string) => setDialog({ kind: "clone", repo }) : undefined;

  return (
    <div className={isPhone ? "phone-root" : "shell"}>
      {isPhone ? (
        <PhoneShell banner={banner} onAddProject={openAdd} onBrowse={onBrowse} onRemove={onRemove} onClone={onClone}>
          {main}
        </PhoneShell>
      ) : (
        <>
          <Sidebar onAddProject={openAdd} onBrowse={onBrowse} onRemove={onRemove} onClone={onClone} />
          <Header runStatusRef={runStatusRef} />
          <main className="shell-main" aria-label={decisionsOpen ? "Decisions" : runnersOpen ? "Runners" : "Pull requests"}>
            {banner}
            <div className="shell-scroll">{main}</div>
            {canRun && <RunPanel returnFocus={runStatusRef} />}
          </main>
        </>
      )}

      {dialog?.kind === "add" && <AddProjectDialog onClose={closeDialog} />}
      {dialog?.kind === "browse" && <FollowPicker repo={dialog.repo} onClose={closeDialog} />}
      {dialog?.kind === "remove" && <RemoveProjectDialog repo={dialog.repo} onClose={closeDialog} />}
      {dialog?.kind === "clone" && <CloneDialog repo={dialog.repo} onClose={closeDialog} />}
      {t3RemoteOpen && <T3RemoteDialog onClose={closeT3Remote} />}
      {githubSignInOpen && <GithubSignInDialog onClose={closeGithubSignIn} />}
    </div>
  );
}

interface ShortcutActions {
  refresh(): void;
  addProject(): void;
  setView(view: View): void;
  dialogOpen: boolean;
}

/** ⌘R refresh, ⌘N add project, ⌘1–3 views (Ctrl on Linux). */
function useShortcuts(actions: ShortcutActions) {
  const ref = useRef(actions);
  ref.current = actions;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!hasMod(e) || e.altKey || e.shiftKey) return;
      const key = e.key.toLowerCase();
      const isOurs = key === "r" || key === "n" || key in VIEW_KEYS;
      if (!isOurs) return;
      // Never let ⌘R reload the web view, even when we ignore it.
      if (key === "r") e.preventDefault();
      if (e.defaultPrevented && key !== "r") return;
      if (ref.current.dialogOpen || focusIsBusy(e.target) || focusIsBusy()) return;
      e.preventDefault();
      if (e.repeat) return;
      if (key === "r") ref.current.refresh();
      else if (key === "n") ref.current.addProject();
      else ref.current.setView(VIEW_KEYS[key]);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
