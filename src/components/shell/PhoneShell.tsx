// The phone's frame, in place of the desktop's sidebar and header: a top bar
// (views button, the view's name and sync state, search and commands), the
// main area, a tab bar for the three main views, and the sidebar as a drawer
// that slides over the list. Shell decides what the main area shows and owns
// the dialogs, as on the desktop.

import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { errorMessage, useApp } from "../../state/store";
import { contributorCount, sameLogin, sameView, viewCounts, type View } from "../../lib/select";
import { openPullRequests } from "../../lib/people";
import { devParam } from "../../mock/devParams";
import { Menu, MenuItem } from "../ui/Menu";
import { TrackContributorDialog } from "../people/TrackContributorDialog";
import { viewTitle } from "./Header";
import { Sidebar, type SidebarProps } from "./Sidebar";
import { formatAgo, useNow } from "./time";
import { NEEDS_ME, screenTitle, listOf, sameScreen } from "../../decisions/nav";
import { useDecisions } from "../../decisions/state/store";
import "./PhoneShell.css";

export const DRAWER_ID = "phone-drawer";

interface PhoneShellProps extends SidebarProps {
  /** Shown above the main area, e.g. the GitHub error banner. */
  banner: ReactNode;
  children: ReactNode;
}

const TABS: { view: View; label: string; key: "mine" | "following" | "needsMe" }[] = [
  { view: { kind: "mine" }, label: "Mine", key: "mine" },
  { view: { kind: "following" }, label: "Following", key: "following" },
  { view: { kind: "needsMe" }, label: "Needs me", key: "needsMe" },
];

export function PhoneShell({ banner, children, onAddProject, onBrowse, onRemove, onClone }: PhoneShellProps) {
  const view = useApp((s) => s.view);
  const decisionScreen = useApp((s) => s.decisionScreen);
  const [drawerOpen, setDrawerOpen] = useState(() => devParam("drawer") === "1");
  const drawerButton = useRef<HTMLButtonElement>(null);

  const closeDrawer = (refocus = true) => {
    setDrawerOpen(false);
    if (refocus) drawerButton.current?.focus({ preventScroll: true });
  };

  // Choosing a view closes the drawer. Only a change counts, not the first render.
  const lastView = useRef(view);
  useEffect(() => {
    if (sameView(lastView.current, view)) return;
    lastView.current = view;
    setDrawerOpen(false);
  }, [view]);
  // So does choosing a screen of the Decisions area.
  const lastScreen = useRef(decisionScreen);
  useEffect(() => {
    if (sameScreen(lastScreen.current, decisionScreen)) return;
    lastScreen.current = decisionScreen;
    setDrawerOpen(false);
  }, [decisionScreen]);

  // An action that opens a dialog closes the drawer first, so the sheet is not stacked on it.
  const fromDrawer =
    <A extends unknown[]>(action: (...args: A) => void) =>
    (...args: A) => {
      closeDrawer(false);
      action(...args);
    };

  return (
    <div className="phone-shell">
      <TopBar drawerOpen={drawerOpen} drawerButton={drawerButton} onOpenDrawer={() => setDrawerOpen(true)} />
      <main className="phone-main" aria-label={decisionScreen ? "Decisions" : view.kind === "runners" ? "Runners" : "Pull requests"}>
        {banner}
        <div className="phone-scroll">{children}</div>
      </main>
      <TabBar />
      <Drawer open={drawerOpen} onClose={() => closeDrawer()}>
        <Sidebar
          onAddProject={fromDrawer(onAddProject)}
          onBrowse={fromDrawer(onBrowse)}
          onRemove={fromDrawer(onRemove)}
          onClone={onClone && fromDrawer(onClone)}
          people={<DrawerPeople onTrack={() => closeDrawer(false)} />}
          onDecisionsAction={() => closeDrawer(false)}
        />
      </Drawer>
    </div>
  );
}

function TopBar({
  drawerOpen,
  drawerButton,
  onOpenDrawer,
}: {
  drawerOpen: boolean;
  drawerButton: RefObject<HTMLButtonElement | null>;
  onOpenDrawer(): void;
}) {
  const view = useApp((s) => s.view);
  const decisionScreen = useApp((s) => s.decisionScreen);
  const setPaletteOpen = useApp((s) => s.setPaletteOpen);
  const openCount = useApp((s) => {
    const v = s.view;
    if (s.decisionScreen) return null;
    if (v.kind === "project") return s.snapshot?.projects.find((p) => p.repo === v.repo)?.openCount ?? null;
    if (v.kind === "all") return s.snapshot && viewCounts(s.snapshot).all;
    if (v.kind === "contributor") return contributorCount(viewCounts(s.snapshot), v.login);
    return null;
  });
  // A decision shows as a full screen of its own; the bar names the list under it.
  const title = decisionScreen ? screenTitle(listOf(decisionScreen)) : viewTitle(view);

  return (
    <header className="phone-bar">
      <button
        ref={drawerButton}
        type="button"
        className="phone-bar__btn"
        aria-label="Views and projects"
        aria-expanded={drawerOpen}
        aria-controls={DRAWER_ID}
        onClick={onOpenDrawer}
      >
        <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
          <path d="M3 5.5h14M3 10h14M3 14.5h14" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
        </svg>
      </button>
      <div className="phone-bar__titles">
        <h1 className="phone-bar__title">{title}</h1>
        <SyncLine openCount={openCount} />
      </div>
      <button
        type="button"
        className="phone-bar__btn"
        aria-label="Search and commands"
        onClick={() => setPaletteOpen(true)}
      >
        <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
          <circle cx="8.6" cy="8.6" r="5.4" fill="none" stroke="currentColor" strokeWidth="1.7" />
          <path d="M12.6 12.6 17 17" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
        </svg>
      </button>
    </header>
  );
}

/** "137 open · Synced 12 s ago". A tap syncs now, as pulling the list does. */
function SyncLine({ openCount }: { openCount: number | null }) {
  const syncing = useApp((s) => s.syncing);
  const syncedAt = useApp((s) => s.snapshot?.github.lastSuccessAt ?? null);
  const signedOut = useApp((s) => s.snapshot?.signInRequired ?? false);
  const refresh = useApp((s) => s.refresh);
  const now = useNow(1000);
  const label = syncing
    ? "Syncing…"
    : signedOut
      ? "Not signed in"
      : syncedAt
        ? `Synced ${formatAgo(syncedAt, now)}`
        : "Not synced yet";
  return (
    <button
      type="button"
      className="phone-bar__sync"
      aria-label={`${label}. Sync now`}
      aria-busy={syncing || undefined}
      onClick={() => {
        if (!syncing) void refresh();
      }}
    >
      {openCount != null && <span>{openCount} open · </span>}
      {syncing && <span className="spinner" aria-hidden="true" />}
      <span>{label}</span>
    </button>
  );
}

function TabBar() {
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const snapshot = useApp((s) => s.snapshot);
  const decisionScreen = useApp((s) => s.decisionScreen);
  const setDecisionScreen = useApp((s) => s.setDecisionScreen);
  const decisions = useDecisions((s) => s.enabled && s.mode === "app");
  const waiting = useDecisions((s) => (s.status === "ready" ? s.needsMe.length : null));
  const counts = viewCounts(snapshot);
  return (
    <nav className="phone-tabs" aria-label="Views">
      {TABS.map(({ view: v, label, key }) => {
        const on = !decisionScreen && sameView(view, v);
        return (
          <button
            key={key}
            type="button"
            className="phone-tab"
            aria-current={on ? "page" : undefined}
            onClick={() => {
              if (!on) setView(v);
            }}
          >
            <TabIcon kind={key} />
            <span className="phone-tab__label">
              {label}
              {snapshot && !snapshot.signInRequired && (
                <>
                  {" "}
                  <span className="phone-tab__n">{counts[key]}</span>
                  <span className="sr-only"> pull requests</span>
                </>
              )}
            </span>
          </button>
        );
      })}
      {decisions && (
        <button
          type="button"
          className="phone-tab"
          aria-current={decisionScreen ? "page" : undefined}
          onClick={() => {
            if (!decisionScreen || decisionScreen.kind !== "needsMe") setDecisionScreen(NEEDS_ME);
          }}
        >
          <TabIcon kind="decisions" />
          <span className="phone-tab__label">
            Decisions
            {waiting != null && (
              <>
                {" "}
                <span className="phone-tab__n">{waiting}</span>
                <span className="sr-only"> waiting for you</span>
              </>
            )}
          </span>
        </button>
      )}
    </nav>
  );
}

function TabIcon({ kind }: { kind: "mine" | "following" | "needsMe" | "decisions" }) {
  const stroke = { fill: "none", stroke: "currentColor", strokeWidth: 1.6, strokeLinecap: "round", strokeLinejoin: "round" } as const;
  return (
    <svg className="phone-tab__icon" viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
      {kind === "mine" && (
        <>
          <circle cx="10" cy="6.6" r="3.3" {...stroke} />
          <path d="M3.6 17.2c.8-3.5 3.3-5.3 6.4-5.3s5.6 1.8 6.4 5.3" {...stroke} />
        </>
      )}
      {kind === "following" && (
        <>
          <path d="M1.8 10S4.8 4.4 10 4.4s8.2 5.6 8.2 5.6-3 5.6-8.2 5.6S1.8 10 1.8 10Z" {...stroke} />
          <circle cx="10" cy="10" r="2.6" {...stroke} />
        </>
      )}
      {kind === "needsMe" && (
        <>
          <path d="M5 13.6V9a5 5 0 0 1 10 0v4.6l1.4 1.6H3.6Z" {...stroke} />
          <path d="M8.2 17.4a1.9 1.9 0 0 0 3.6 0" {...stroke} />
        </>
      )}
      {kind === "decisions" && (
        <>
          <path d="M10 2.8v14.4M10 5.2 3.6 7.4M10 5.2l6.4 2.2" {...stroke} />
          <path d="M1.8 12.4 3.6 7.4l1.8 5a1.9 1.9 0 0 1-3.6 0ZM14.6 12.4l1.8-5 1.8 5a1.9 1.9 0 0 1-3.6 0ZM6.6 17.2h6.8" {...stroke} />
        </>
      )}
    </svg>
  );
}

/**
 * The drawer: slides in from the left over a scrim. Closes on the scrim, the
 * close button, Esc, or (in PhoneShell) when a view is chosen. Stays mounted
 * while closed, hidden and inert, so it can slide out and keeps its scroll.
 */
function Drawer({ open, onClose, children }: { open: boolean; onClose(): void; children: ReactNode }) {
  const closeButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (open) closeButton.current?.focus({ preventScroll: true });
  }, [open]);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  };

  return (
    <div className={`phone-drawer-layer${open ? " open" : ""}`} aria-hidden={!open || undefined} inert={!open}>
      <div className="phone-scrim" onClick={onClose} />
      <div
        id={DRAWER_ID}
        className="phone-drawer"
        role="dialog"
        aria-modal={open || undefined}
        aria-label="Views and projects"
        onKeyDown={onKeyDown}
      >
        <div className="phone-drawer__head">
          <span className="phone-drawer__app">PR Status</span>
          <button ref={closeButton} type="button" className="phone-bar__btn" aria-label="Close" onClick={onClose}>
            <svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true">
              <path d="M5 5l10 10M15 5 5 15" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
            </svg>
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}

const NO_ONE: string[] = [];

/**
 * Everyone's pull requests together, then the tracked contributors, in the
 * drawer (on the desktop they are in the header's person switcher): one row
 * each, with a menu to stop tracking a person, and "Track contributor".
 */
function DrawerPeople({ onTrack }: { onTrack(): void }) {
  const view = useApp((s) => s.view);
  const snapshot = useApp((s) => s.snapshot);
  const contributors = useApp((s) => s.config?.contributors ?? NO_ONE);
  const setView = useApp((s) => s.setView);
  const untrack = useApp((s) => s.untrackContributor);
  const [tracking, setTracking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const counts = viewCounts(snapshot);

  const stopTracking = async (login: string) => {
    setError(null);
    try {
      await untrack(login);
    } catch (e) {
      setError(`Could not stop tracking ${login}: ${errorMessage(e)}`);
    }
  };

  return (
    <nav className="sidebar-section phone-people" aria-labelledby="sidebar-people">
      <h2 id="sidebar-people" className="sidebar-heading">
        People
      </h2>
      <ul className="nav-list">
        <li className="nav-row">
          <button
            type="button"
            className={`nav${view.kind === "all" ? " on" : ""}`}
            aria-current={view.kind === "all" ? "page" : undefined}
            onClick={() => setView({ kind: "all" })}
          >
            <span className="nav-label">All</span>
            <span className="n">
              {counts.all}
              <span className="sr-only">, {openPullRequests(counts.all)}</span>
            </span>
          </button>
        </li>
        {contributors.map((login) => (
          <PersonRow
            key={login}
            login={login}
            count={contributorCount(counts, login)}
            on={view.kind === "contributor" && sameLogin(view.login, login)}
            onSelect={() => setView({ kind: "contributor", login })}
            onStop={() => void stopTracking(login)}
          />
        ))}
      </ul>
      {error && (
        <p className="phone-people__error" role="alert">
          {error}
        </p>
      )}
      <button
        type="button"
        className="nav add"
        onClick={() => {
          onTrack();
          setTracking(true);
        }}
      >
        + Track contributor
      </button>
      {tracking && <TrackContributorDialog onClose={() => setTracking(false)} />}
    </nav>
  );
}

function PersonRow({
  login,
  count,
  on,
  onSelect,
  onStop,
}: {
  login: string;
  count: number;
  on: boolean;
  onSelect(): void;
  onStop(): void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  const more = useRef<HTMLButtonElement>(null);
  return (
    <li className={`nav-row project${menuOpen ? " menu-open" : ""}`}>
      <div className="project-line">
        <button type="button" className={`nav${on ? " on" : ""}`} aria-current={on ? "page" : undefined} onClick={onSelect}>
          <span className="nav-label">{login}</span>
          <span className="n">
            {count}
            <span className="sr-only">, {openPullRequests(count)}</span>
          </span>
        </button>
        <button
          ref={more}
          type="button"
          className="nav-more"
          aria-label={`Actions for ${login}`}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={() => setMenuOpen((o) => !o)}
        >
          ⋯
        </button>
        {menuOpen && (
          <Menu
            anchor={more}
            label={`Actions for ${login}`}
            caption={login}
            onClose={(refocus) => {
              setMenuOpen(false);
              if (refocus) more.current?.focus();
            }}
          >
            <MenuItem
              danger
              onSelect={() => {
                setMenuOpen(false);
                onStop();
              }}
            >
              Stop tracking {login}
            </MenuItem>
          </Menu>
        )}
      </div>
    </li>
  );
}
