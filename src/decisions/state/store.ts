// The Decisions area's state: what the backend last said, refreshed on its
// change events. Components read it with `useDecisions(selector)`.
//
// Without a `DecisionsProvider` (the existing pull request tests, and any
// screen that never wires the area in) the hooks read an inert store whose
// `enabled` is false, so nothing about decisions shows.
//
// Every mutation passes the version the person was looking at, and rejects
// with a `DecisionsError`. On `version_conflict` the store reads the decision
// again and keeps one plain sentence for it in `notices`.

import { createContext, createElement, useContext, type ReactNode } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import { toDecisionsError, type DecisionsApi, type DecisionsFeatures, type Unsubscribe } from "../api";
import type {
  ActionView,
  Answer,
  DecisionId,
  DecisionOption,
  DecisionView,
  DecisionsChange,
  DecisionsConnection,
  DeferUntil,
  Device,
  CreateDeviceResponse,
  GoalsView,
  IdempotencyKey,
  InboxDraft,
  Level,
  LinkId,
  LogEntry,
  MeResponse,
  NewDecision,
  NewLink,
  Person,
  PlanResponse,
  RecordOutcomeResponse,
  RunnerSettings,
} from "../types";
import { OPEN_STATUS_FILTER } from "../lib/text";

/** What the decision page says after an edit lost to someone else's. */
export const CHANGED_NOTICE = "This decision changed while you had it open, so it now shows the latest version.";

export interface LogFilters {
  person: string;
  project: string;
  area: string;
  /** `YYYY-MM-DD`, inclusive. */
  from: string;
  /** `YYYY-MM-DD`, inclusive. */
  to: string;
  text: string;
}

export const NO_LOG_FILTERS: LogFilters = { person: "", project: "", area: "", from: "", to: "", text: "" };

export interface LogState {
  filters: LogFilters;
  entries: LogEntry[];
  cursor: string | null;
  loading: boolean;
  loaded: boolean;
  error: string | null;
}

export type DecisionsDialog = { kind: "new"; draft?: InboxDraft } | { kind: "settings" };

export interface DecisionsState {
  /** False in the inert store: the area is not wired in. */
  enabled: boolean;
  mode: "app" | "web";
  features: DecisionsFeatures;
  /** The web page's "Sign in with GitHub" address; null in the app. */
  signInUrl: string | null;
  status: "loading" | "ready" | "error";
  loadError: string | null;
  connection: DecisionsConnection | null;
  me: MeResponse | null;
  /** The viewer's decisions waiting for them, in the backend's order. */
  needsMe: DecisionView[];
  /** Every open decision (draft, grading, needs you, deferred), in importance order. */
  open: DecisionView[];
  /** Decisions read one by one, by id. */
  views: Record<DecisionId, DecisionView>;
  /** Why a decision could not be read, by id. */
  missing: Record<DecisionId, string>;
  actions: Record<DecisionId, ActionView[]>;
  /** Each decision's history, oldest first. */
  history: Record<DecisionId, LogEntry[]>;
  notices: Record<DecisionId, string>;
  /** New inbox drafts, newest first. */
  inbox: InboxDraft[];
  goals: GoalsView | null;
  goalsError: string | null;
  runner: RunnerSettings | null;
  log: LogState;
  dialog: DecisionsDialog | null;

  init(): Promise<Unsubscribe>;
  /** Reads the connection, who the viewer is, Needs me, the open decisions and the inbox again. */
  reload(): Promise<void>;
  /** Reads one decision, its actions and its history. Never rejects. */
  load(id: DecisionId): Promise<void>;
  loadGoals(): Promise<void>;
  loadLog(filters?: LogFilters): Promise<void>;
  loadMoreLog(): Promise<void>;
  loadInbox(): Promise<void>;
  loadRunner(): Promise<void>;
  setDialog(dialog: DecisionsDialog | null): void;
  dismissNotice(id: DecisionId): void;

  // These reject with a `DecisionsError`.
  previewPlan(id: DecisionId, answer: Answer, note: string | null): Promise<PlanResponse>;
  recordOutcome(id: DecisionId, version: number, answer: Answer, note: string | null): Promise<RecordOutcomeResponse>;
  confirmPlan(id: DecisionId, version: number): Promise<void>;
  defer(id: DecisionId, version: number, until: DeferUntil): Promise<void>;
  resume(id: DecisionId, version: number): Promise<void>;
  withdraw(id: DecisionId, version: number, reason: string | null): Promise<void>;
  replace(id: DecisionId, version: number, by: DecisionId): Promise<void>;
  notADecision(id: DecisionId, version: number, reason: string | null): Promise<void>;
  regrade(id: DecisionId, reason: string | null): Promise<void>;
  handTo(id: DecisionId, version: number, login: string): Promise<void>;
  addOption(id: DecisionId, version: number, option: DecisionOption): Promise<void>;
  addLink(id: DecisionId, version: number, link: NewLink): Promise<void>;
  removeLink(id: DecisionId, version: number, link: LinkId): Promise<void>;
  askFollowUp(id: DecisionId, text: string): Promise<void>;
  comment(id: DecisionId, text: string): Promise<void>;
  /** Resolves to the decision in the team register. */
  moveToTeam(id: DecisionId, version: number): Promise<DecisionView>;
  /** Files a decision; `level`, when given, is set right after (the decider's own override). */
  file(key: IdempotencyKey, filing: NewDecision, level: Level | null): Promise<DecisionView>;
  confirmDraft(draft: InboxDraft, filing: NewDecision, level: Level | null): Promise<DecisionView>;
  dismissDraft(draft: InboxDraft, reason: string): Promise<void>;
  find(text: string): Promise<DecisionView[]>;
  people(): Promise<Person[]>;
  addPerson(login: string): Promise<Person>;
  removePerson(login: string): Promise<void>;
  devices(): Promise<Device[]>;
  createDevice(name: string): Promise<CreateDeviceResponse>;
  revokeDevice(id: string): Promise<void>;
  setAddress(address: string | null): Promise<void>;
  /** The token goes to the backend and is not kept here. */
  signIn(token: string): Promise<void>;
  signOut(): Promise<void>;
  setRunner(settings: RunnerSettings): Promise<void>;
}

export type DecisionsStore = StoreApi<DecisionsState>;

const NO_FEATURES: DecisionsFeatures = { restricted: false, followUp: false, goals: false, runner: false, connectionSettings: false };

function replaceIn(list: DecisionView[], view: DecisionView): DecisionView[] {
  return list.some((v) => v.decision.id === view.decision.id)
    ? list.map((v) => (v.decision.id === view.decision.id ? view : v))
    : list;
}

function without<T>(record: Record<string, T>, key: string): Record<string, T> {
  if (!(key in record)) return record;
  const next = { ...record };
  delete next[key];
  return next;
}

/** A day as an RFC 3339 time: the start of `from`, or the end of `to`, in local time. */
export function dayBound(day: string, end: boolean): string | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day)) return null;
  const [y, m, d] = day.split("-").map(Number);
  const t = new Date(y, m - 1, end ? d + 1 : d);
  return Number.isNaN(t.getTime()) ? null : t.toISOString();
}

export interface DecisionsStoreOptions {
  mode?: "app" | "web";
}

export function createDecisionsStore(api: DecisionsApi, options: DecisionsStoreOptions = {}): DecisionsStore {
  return createStore<DecisionsState>()((set, get) => {
    let listsInFlight: Promise<void> | null = null;
    let listsAgain = false;

    /** Reads Needs me and the open decisions again; calls that overlap run once more after. */
    const refreshLists = async (): Promise<void> => {
      if (listsInFlight) {
        listsAgain = true;
        return listsInFlight;
      }
      listsInFlight = (async () => {
        do {
          listsAgain = false;
          try {
            const [needsMe, open] = await Promise.all([
              api.needsMe(),
              api.list({ status: OPEN_STATUS_FILTER, order: "importance", limit: 200 }).then((p) => p.items),
            ]);
            set({ needsMe, open });
          } catch {
            // Keep what is shown; the next change or reload tries again.
          }
        } while (listsAgain);
      })();
      try {
        await listsInFlight;
      } finally {
        listsInFlight = null;
      }
    };

    /** Shows a decision the backend just answered with, everywhere it is listed. */
    const accept = (view: DecisionView) => {
      const id = view.decision.id;
      const s = get();
      set({
        views: { ...s.views, [id]: view },
        missing: without(s.missing, id),
        needsMe: replaceIn(s.needsMe, view),
        open: replaceIn(s.open, view),
      });
      void refreshLists();
    };

    const versionOf = (id: DecisionId, version: number) => version ?? get().views[id]?.decision.version;

    /** Runs an edit of one decision: on a version conflict, says so and reads it again. */
    const edit = async <T>(id: DecisionId, run: () => Promise<T>): Promise<T> => {
      try {
        const result = await run();
        set({ notices: without(get().notices, id) });
        return result;
      } catch (e) {
        const error = toDecisionsError(e);
        if (error.code === "version_conflict") {
          set({ notices: { ...get().notices, [id]: CHANGED_NOTICE } });
          await get().load(id);
        }
        throw error;
      }
    };

    const loadHistory = async (id: DecisionId) => {
      try {
        const page = await api.events({ decision: id, limit: 200 });
        set({ history: { ...get().history, [id]: [...page.items].reverse() } });
      } catch {
        // The page shows the decision without its history.
      }
    };

    const loadActions = async (id: DecisionId) => {
      try {
        set({ actions: { ...get().actions, [id]: await api.actions(id) } });
      } catch {
        // The page shows the outcome without the actions' states.
      }
    };

    const onChange = (change: DecisionsChange) => {
      if (change.subject === "connection") {
        set({ connection: change.connection });
        void get().reload();
        return;
      }
      if (change.subject === "inbox") {
        void get().loadInbox();
        return;
      }
      const id = change.decision;
      if (get().views[id]) void get().load(id);
      void refreshLists();
      if (get().goals) void get().loadGoals();
      if (get().log.loaded && change.change === "decided") void get().loadLog();
    };

    const logQuery = (filters: LogFilters, cursor: string | null) => ({
      kind: "decided" as const,
      person: filters.person.trim().replace(/^@/, "") || null,
      project: filters.project.trim() || null,
      area: filters.area.trim() || null,
      text: filters.text.trim() || null,
      from: dayBound(filters.from, false),
      to: dayBound(filters.to, true),
      cursor,
      limit: 50,
    });
    /** The backend may not know `area` yet: the rows are filtered here too. */
    const byArea = (entries: LogEntry[], area: string) =>
      area.trim() ? entries.filter((e) => (e.area ?? "").toLowerCase() === area.trim().toLowerCase()) : entries;

    return {
      enabled: true,
      mode: options.mode ?? "app",
      features: api.features,
      signInUrl: api.signInUrl,
      status: "loading",
      loadError: null,
      connection: null,
      me: null,
      needsMe: [],
      open: [],
      views: {},
      missing: {},
      actions: {},
      history: {},
      notices: {},
      inbox: [],
      goals: null,
      goalsError: null,
      runner: null,
      log: { filters: NO_LOG_FILTERS, entries: [], cursor: null, loading: false, loaded: false, error: null },
      dialog: null,

      async init() {
        const unsubscribe = await api.onChange(onChange);
        await get().reload();
        return unsubscribe;
      },

      async reload() {
        const connection = await api.connection().catch(() => null);
        set({ connection });
        try {
          const me = await api.whoAmI();
          const [needsMe, open] = await Promise.all([
            api.needsMe(),
            api.list({ status: OPEN_STATUS_FILTER, order: "importance", limit: 200 }).then((p) => p.items),
          ]);
          set({ me, needsMe, open, status: "ready", loadError: null });
        } catch (e) {
          const error = toDecisionsError(e);
          if (error.code === "unauthorized" && connection?.state !== "signedOut") {
            set({ connection: { address: connection?.address ?? null, state: "signedOut", login: null, message: error.message } });
          }
          set({ status: "error", loadError: error.message });
          return;
        }
        void get().loadInbox();
        if (get().features.runner) void get().loadRunner();
      },

      async load(id) {
        try {
          const view = await api.read(id);
          set({ views: { ...get().views, [id]: view }, missing: without(get().missing, id) });
        } catch (e) {
          set({ missing: { ...get().missing, [id]: toDecisionsError(e).message } });
          return;
        }
        await Promise.all([loadActions(id), loadHistory(id)]);
      },

      async loadGoals() {
        try {
          set({ goals: await api.goals(), goalsError: null });
        } catch (e) {
          set({ goalsError: toDecisionsError(e).message });
        }
      },

      async loadLog(filters) {
        const f = filters ?? get().log.filters;
        set({ log: { ...get().log, filters: f, loading: true, error: null } });
        try {
          const page = await api.events(logQuery(f, null));
          if (get().log.filters !== f) return;
          set({ log: { filters: f, entries: byArea(page.items, f.area), cursor: page.nextCursor, loading: false, loaded: true, error: null } });
        } catch (e) {
          if (get().log.filters !== f) return;
          set({ log: { ...get().log, loading: false, loaded: true, error: toDecisionsError(e).message } });
        }
      },

      async loadMoreLog() {
        const log = get().log;
        if (!log.cursor || log.loading) return;
        set({ log: { ...log, loading: true, error: null } });
        try {
          const page = await api.events(logQuery(log.filters, log.cursor));
          const now = get().log;
          if (now.filters !== log.filters) return;
          set({ log: { ...now, entries: [...now.entries, ...byArea(page.items, log.filters.area)], cursor: page.nextCursor, loading: false } });
        } catch (e) {
          set({ log: { ...get().log, loading: false, error: toDecisionsError(e).message } });
        }
      },

      async loadInbox() {
        try {
          const page = await api.inbox({ state: "new", limit: 200 });
          set({ inbox: page.items });
        } catch {
          // Keep what is shown.
        }
      },

      async loadRunner() {
        try {
          set({ runner: await api.runnerSettings() });
        } catch {
          set({ runner: null });
        }
      },

      setDialog: (dialog) => set({ dialog }),
      dismissNotice: (id) => set({ notices: without(get().notices, id) }),

      previewPlan: (id, answer, note) => api.previewPlan(id, { answer, note }),

      async recordOutcome(id, version, answer, note) {
        const result = await edit(id, () => api.recordOutcome(id, { expectedVersion: versionOf(id, version), answer, note }));
        accept(result.decision);
        set({ actions: { ...get().actions, [id]: result.actions.map((action) => ({ action, queuedReason: null })) } });
        void loadHistory(id);
        return result;
      },

      async confirmPlan(id, version) {
        const actions = await edit(id, () => api.confirmPlan(id, { expectedVersion: versionOf(id, version) }));
        set({ actions: { ...get().actions, [id]: actions } });
        void get().load(id);
      },

      async defer(id, version, until) {
        accept(await edit(id, () => api.defer(id, { expectedVersion: version, until })));
        void loadHistory(id);
      },
      async resume(id, version) {
        accept(await edit(id, () => api.resume(id, { expectedVersion: version })));
        void loadHistory(id);
      },
      async withdraw(id, version, reason) {
        accept(await edit(id, () => api.withdraw(id, { expectedVersion: version, reason })));
        void loadHistory(id);
      },
      async replace(id, version, by) {
        accept(await edit(id, () => api.replace(id, { expectedVersion: version, by })));
        void loadHistory(id);
      },
      async notADecision(id, version, reason) {
        accept(await edit(id, () => api.notADecision(id, { expectedVersion: version, reason })));
        void loadHistory(id);
      },
      async regrade(id, reason) {
        const result = await edit(id, () => api.requestRegrade(id, { reason }));
        accept(result.decision);
        void loadHistory(id);
      },
      async handTo(id, version, login) {
        accept(await edit(id, () => api.update(id, { expectedVersion: version, changes: [{ field: "decider", value: login.trim().replace(/^@/, "") }] })));
        void loadHistory(id);
      },
      async addOption(id, version, option) {
        accept(await edit(id, () => api.addOption(id, { expectedVersion: version, option })));
        void loadHistory(id);
      },
      async addLink(id, version, link) {
        const result = await edit(id, () => api.addLink(id, { expectedVersion: version, link }));
        accept(result.decision);
        void loadHistory(id);
      },
      async removeLink(id, version, link) {
        accept(await edit(id, () => api.removeLink(id, link, { expectedVersion: version })));
        void loadHistory(id);
      },
      async askFollowUp(id, text) {
        await api.askFollowUp(id, { text });
        // The question is on the decision's history now.
        void loadHistory(id);
      },
      async comment(id, text) {
        const event = await api.comment(id, { text });
        const view = get().views[id];
        const entry: LogEntry = {
          event,
          question: view?.decision.question ?? "",
          project: view?.decision.project ?? null,
          area: view?.decision.area ?? null,
        };
        const history = get().history[id] ?? [];
        if (!history.some((h) => h.event.id === event.id)) set({ history: { ...get().history, [id]: [...history, entry] } });
      },
      async moveToTeam(id, version) {
        const moved = await edit(id, () => api.moveToTeam(id, { expectedVersion: version }));
        accept(moved);
        void get().load(id);
        return moved;
      },

      async file(key, filing, level) {
        const result = await api.file({ key, filing, thread: null });
        let view = result.decision;
        if (level && !result.alreadyExisted) {
          view = await api.update(view.decision.id, { expectedVersion: view.decision.version, changes: [{ field: "level", value: level }] });
        }
        accept(view);
        return view;
      },
      async confirmDraft(draft, filing, level) {
        const result = await api.confirmDraft(draft.id, { filing });
        let view = result.decision;
        if (level) {
          view = await api.update(view.decision.id, { expectedVersion: view.decision.version, changes: [{ field: "level", value: level }] });
        }
        set({ inbox: get().inbox.filter((d) => d.id !== draft.id) });
        accept(view);
        return view;
      },
      async dismissDraft(draft, reason) {
        const before = get().inbox;
        // Safe to show at once: on a failure the draft comes back.
        set({ inbox: before.filter((d) => d.id !== draft.id) });
        try {
          await api.dismissDraft(draft.id, { reason });
        } catch (e) {
          set({ inbox: get().inbox.some((d) => d.id === draft.id) ? get().inbox : before });
          throw toDecisionsError(e);
        }
      },
      find: (text) => api.find({ text, limit: 5, includeClosed: true }),

      people: () => api.people(),
      addPerson: (login) => api.addPerson({ login: login.trim().replace(/^@/, "") }),
      removePerson: (login) => api.removePerson(login),
      devices: () => api.devices(),
      createDevice: (name) => api.createDevice({ name: name.trim() }),
      revokeDevice: (id) => api.revokeDevice(id),

      async setAddress(address) {
        set({ connection: await api.setAddress(address) });
      },
      async signIn(token) {
        set({ connection: await api.signIn(token) });
        void get().reload();
      },
      async signOut() {
        set({ connection: await api.signOut() });
        void get().reload();
      },
      async setRunner(settings) {
        const before = get().runner;
        // Shown at once so the switch answers the click; put back on a failure.
        set({ runner: settings });
        try {
          set({ runner: await api.setRunnerSettings(settings) });
        } catch (e) {
          set({ runner: before });
          throw toDecisionsError(e);
        }
      },
    };
  });
}

/** A store that is never initialised: what the hooks read without a provider. */
function inertStore(): DecisionsStore {
  const nothing = () => Promise.reject(new Error("The Decisions area is not set up here."));
  const store = createDecisionsStore(
    new Proxy({} as DecisionsApi, {
      get: (_target, key) => (key === "features" ? NO_FEATURES : key === "signInUrl" ? null : nothing),
    }),
  );
  store.setState({ enabled: false, status: "ready" });
  return store;
}

const INERT = inertStore();

const DecisionsContext = createContext<DecisionsStore | null>(null);

export function DecisionsProvider({ store, children }: { store: DecisionsStore; children: ReactNode }) {
  return createElement(DecisionsContext.Provider, { value: store }, children);
}

export function useDecisions<T>(selector: (state: DecisionsState) => T): T {
  const store = useContext(DecisionsContext) ?? INERT;
  return useStore(store, selector);
}

/** The store itself, for effects that read it without re-rendering. */
export function useDecisionsStore(): DecisionsStore {
  return useContext(DecisionsContext) ?? INERT;
}
