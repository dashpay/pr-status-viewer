import { beforeEach, describe, expect, it, vi } from "vitest";
// Core's own file, so the route table below cannot drift from it.
import coreRoutes from "../../crates/decisions-core/src/api/routes.rs?raw";

const invoke = vi.fn();
const listen = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: (...args: unknown[]) => listen(...args) }));

import {
  createHttpDecisionsApi,
  createTauriDecisionsApi,
  DecisionsError,
  fillRoute,
  httpError,
  queryString,
  ROUTES,
  STREAM_EVENT_NAME,
  TAURI_CONTRACT,
  TAURI_EVENT,
  toDecisionsError,
  UNREACHABLE_MESSAGE,
  type DecisionsApi,
  type TauriCommand,
} from "./api";
import type { DecisionsChange, DecisionOption, NewDecision, RunnerSettings } from "./types";

const OPTION: DecisionOption = {
  id: "C",
  title: "Wait",
  whatItMeans: "Nothing.",
  pros: [],
  cons: [],
  whatHappensNext: "Nothing.",
  effort: "none",
  canBeUndone: true,
  source: "person",
};
const FILING: NewDecision = {
  question: "Which?",
  whyItMatters: "It matters.",
  decider: "sam",
  project: null,
  area: null,
  cannotBeUndone: false,
  options: [OPTION, { ...OPTION, id: "D" }],
  authorPick: null,
  links: [],
  linkedDecisions: [],
  readAt: [],
  dueAt: null,
  visibility: "team",
};
const RUNNER: RunnerSettings = { enabled: true, maxStartsPerDay: 3, gradeNewDecisions: false };

/** One call of every method, with made-up arguments. */
function callEveryMethod(api: DecisionsApi): Record<string, () => Promise<unknown>> {
  return {
    whoAmI: () => api.whoAmI(),
    needsMe: () => api.needsMe(),
    list: () => api.list({ status: "needsYou" }),
    read: () => api.read("D-12"),
    find: () => api.find({ text: "host" }),
    file: () => api.file({ key: "ui-key-0001", filing: FILING, thread: null }),
    update: () => api.update("D-12", { expectedVersion: 4, changes: [{ field: "decider", value: "ana" }] }),
    addOption: () => api.addOption("D-12", { expectedVersion: 4, option: OPTION }),
    editOption: () => api.editOption("D-12", "C", { expectedVersion: 4, option: OPTION }),
    removeOption: () => api.removeOption("D-12", "B", { expectedVersion: 4 }),
    addLink: () => api.addLink("D-12", { expectedVersion: 4, link: { target: { kind: "thread", thread: "t1" }, direction: "blocks", onChoice: [] } }),
    removeLink: () => api.removeLink("D-12", "2", { expectedVersion: 4 }),
    previewPlan: () => api.previewPlan("D-12", { answer: { kind: "option", option: "B" }, note: null }),
    recordOutcome: () => api.recordOutcome("D-12", { expectedVersion: 4, answer: { kind: "option", option: "B" }, note: "Go." }),
    confirmPlan: () => api.confirmPlan("D-12", { expectedVersion: 5 }),
    actions: () => api.actions("D-12"),
    defer: () => api.defer("D-12", { expectedVersion: 4, until: { kind: "event", name: "the release" } }),
    resume: () => api.resume("D-12", { expectedVersion: 4 }),
    withdraw: () => api.withdraw("D-12", { expectedVersion: 4, reason: null }),
    replace: () => api.replace("D-12", { expectedVersion: 4, by: "D-13" }),
    notADecision: () => api.notADecision("D-12", { expectedVersion: 4, reason: "Duplicate" }),
    requestRegrade: () => api.requestRegrade("D-12", { reason: null }),
    askFollowUp: () => api.askFollowUp("D-12", { text: "Why?" }),
    comment: () => api.comment("D-12", { text: "Looks right." }),
    moveToTeam: () => api.moveToTeam("L-3", { expectedVersion: 2 }),
    events: () => api.events({ kind: "decided", person: "sam" }),
    inbox: () => api.inbox({ state: "new" }),
    confirmDraft: () => api.confirmDraft("i1", { filing: null }),
    dismissDraft: () => api.dismissDraft("i1", { reason: "Duplicate" }),
    goals: () => api.goals(),
    people: () => api.people(),
    addPerson: () => api.addPerson({ login: "ana" }),
    removePerson: () => api.removePerson("ana"),
    devices: () => api.devices(),
    createDevice: () => api.createDevice({ name: "Mac" }),
    revokeDevice: () => api.revokeDevice("d1"),
    connection: () => api.connection(),
    setAddress: () => api.setAddress("https://decisions.example.org"),
    signIn: () => api.signIn("token-value"),
    signOut: () => api.signOut(),
    runnerSettings: () => api.runnerSettings(),
    setRunnerSettings: () => api.setRunnerSettings(RUNNER),
  };
}

/** Enough of every answer for the implementations to unwrap. */
const ANY_ANSWER = {
  decision: { decision: { id: "D-12" } },
  decisions: [],
  actions: [],
  event: { id: "e1" },
  draft: { id: "i1" },
  people: [],
  person: { login: "ana" },
  devices: [],
  login: "QuantumExplorer",
  items: [],
  nextCursor: null,
};

describe("the Tauri implementation", () => {
  beforeEach(() => {
    invoke.mockReset();
    listen.mockReset();
    invoke.mockResolvedValue(ANY_ANSWER);
  });

  it("should call exactly the commands in the contract table, each from the method the table names", async () => {
    const api = createTauriDecisionsApi();
    const used = new Map<string, string>();
    for (const [method, call] of Object.entries(callEveryMethod(api))) {
      invoke.mockClear();
      await call();
      expect(invoke, method).toHaveBeenCalledTimes(1);
      used.set(invoke.mock.calls[0][0] as string, method);
    }
    expect([...used.keys()].sort()).toEqual(Object.keys(TAURI_CONTRACT).sort());
    for (const [command, method] of used) expect(TAURI_CONTRACT[command as TauriCommand].method, command).toBe(method);
    // Every method of the interface is covered by the table.
    const methods = Object.keys(api).filter((k) => typeof (api as unknown as Record<string, unknown>)[k] === "function" && k !== "onChange");
    expect(methods.sort()).toEqual([...used.values()].sort());
  });

  it("should send core's bodies whole under `request` and `query`, and ids beside them", async () => {
    const api = createTauriDecisionsApi();
    await api.update("D-12", { expectedVersion: 4, changes: [{ field: "level", value: "high" }] });
    expect(invoke).toHaveBeenLastCalledWith("decisions_update", {
      id: "D-12",
      request: { expectedVersion: 4, changes: [{ field: "level", value: "high" }] },
    });
    await api.removeOption("D-12", "B", { expectedVersion: 4 });
    expect(invoke).toHaveBeenLastCalledWith("decisions_remove_option", { id: "D-12", option: "B", query: { expectedVersion: 4 } });
    await api.list({ status: "needsYou,grading" });
    expect(invoke).toHaveBeenLastCalledWith("decisions_list", { query: { status: "needsYou,grading" } });
    await api.signIn("token-value");
    expect(invoke).toHaveBeenLastCalledWith("decisions_sign_in", { token: "token-value" });
    await api.whoAmI();
    expect(invoke).toHaveBeenLastCalledWith("decisions_who_am_i", {});
  });

  it("should answer with the decision view inside core's response", async () => {
    invoke.mockResolvedValue({ decision: { decision: { id: "D-12", version: 5 } } });
    const view = await createTauriDecisionsApi().read("D-12");
    expect(view).toEqual({ decision: { id: "D-12", version: 5 } });
  });

  it("should reject with core's error body as a DecisionsError", async () => {
    invoke.mockRejectedValue({ code: "version_conflict", message: "It changed.", problems: [], currentVersion: 6, retryAfterSeconds: null });
    const error = await createTauriDecisionsApi()
      .read("D-12")
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "version_conflict", message: "It changed.", currentVersion: 6 });
  });

  it("should follow the decisions-changed event", async () => {
    const unlisten = vi.fn();
    listen.mockResolvedValue(unlisten);
    const seen: DecisionsChange[] = [];
    const stop = await createTauriDecisionsApi().onChange((c) => seen.push(c));
    expect(listen).toHaveBeenCalledWith(TAURI_EVENT, expect.any(Function));
    expect(TAURI_EVENT).toBe("decisions-changed");
    const change: DecisionsChange = { subject: "inbox", seq: 1, at: "2026-12-16T12:00:00Z", draft: "i1" };
    (listen.mock.calls[0][1] as (e: { payload: DecisionsChange }) => void)({ payload: change });
    expect(seen).toEqual([change]);
    stop();
    expect(unlisten).toHaveBeenCalled();
  });

  it("should document every command with its errors", () => {
    for (const [command, doc] of Object.entries(TAURI_CONTRACT)) {
      expect(command).toMatch(/^decisions_[a-z_]+$/);
      expect(doc.when.length, command).toBeGreaterThan(10);
      expect(doc.errors.length, command).toBeGreaterThan(0);
    }
  });
});

describe("the HTTP implementation's routes", () => {
  it("should mirror core's routes.rs constant for constant", () => {
    const core = Object.fromEntries([...coreRoutes.matchAll(/pub const (\w+): &str = "([^"]*)";/g)].map((m) => [m[1], m[2]]));
    const { STREAM_EVENT_NAME: eventName, ...routes } = core;
    expect(routes).toEqual(ROUTES);
    expect(eventName).toBe(STREAM_EVENT_NAME);
  });

  it("should fill placeholders in order, escaping each segment", () => {
    expect(fillRoute(ROUTES.DECISION, "D-12")).toBe("/api/v1/decisions/D-12");
    expect(fillRoute(ROUTES.DECISION_OPTION, "L-3", "B")).toBe("/api/v1/decisions/L-3/options/B");
    expect(fillRoute(ROUTES.PERSON, "a b")).toBe("/api/v1/people/a%20b");
    expect(fillRoute(ROUTES.DECISION_OPTION, "D-1")).toBe("/api/v1/decisions/D-1/options/{option}");
  });

  it("should write a flat query, leaving out what is not set", () => {
    expect(queryString({ decider: "sam", status: "needsYou,grading", limit: 5, text: "", cursor: null, project: undefined })).toBe(
      "?decider=sam&status=needsYou%2Cgrading&limit=5",
    );
    expect(queryString({ includeClosed: false })).toBe("?includeClosed=false");
    expect(queryString({})).toBe("");
  });
});

interface Sent {
  method: string;
  url: string;
  body: unknown;
  credentials: RequestCredentials | undefined;
}

function fakeFetch(answer: (sent: Sent) => { status: number; body: string }) {
  const sent: Sent[] = [];
  const fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const s: Sent = {
      method: init?.method ?? "GET",
      url: String(input),
      body: init?.body ? JSON.parse(init.body as string) : undefined,
      credentials: init?.credentials,
    };
    sent.push(s);
    const { status, body } = answer(s);
    return { ok: status >= 200 && status < 300, status, text: async () => body } as Response;
  });
  return { fetch: fetch as unknown as typeof globalThis.fetch, sent };
}

const ok = (body: unknown = ANY_ANSWER) => ({ status: 200, body: JSON.stringify(body) });

describe("the HTTP implementation", () => {
  it("should send each call to core's route with the cookie", async () => {
    const { fetch, sent } = fakeFetch(() => ok());
    const api = createHttpDecisionsApi({ fetch, eventSource: null });
    const call = callEveryMethod(api);
    const expectCall = async (method: string, verb: string, url: string, body?: unknown) => {
      sent.length = 0;
      await call[method]();
      const last = sent[sent.length - 1];
      expect({ method: last.method, url: last.url }, method).toEqual({ method: verb, url });
      if (body !== undefined) expect(last.body, method).toEqual(body);
      expect(last.credentials, method).toBe("same-origin");
    };
    await expectCall("read", "GET", "/api/v1/decisions/D-12");
    await expectCall("list", "GET", "/api/v1/decisions?status=needsYou");
    await expectCall("find", "GET", "/api/v1/decisions/find?text=host");
    await expectCall("file", "POST", "/api/v1/decisions", { key: "ui-key-0001", filing: FILING, thread: null });
    await expectCall("update", "PATCH", "/api/v1/decisions/D-12", { expectedVersion: 4, changes: [{ field: "decider", value: "ana" }] });
    await expectCall("addOption", "POST", "/api/v1/decisions/D-12/options");
    await expectCall("editOption", "PUT", "/api/v1/decisions/D-12/options/C");
    await expectCall("removeOption", "DELETE", "/api/v1/decisions/D-12/options/B?expectedVersion=4");
    await expectCall("addLink", "POST", "/api/v1/decisions/D-12/links");
    await expectCall("removeLink", "DELETE", "/api/v1/decisions/D-12/links/2?expectedVersion=4");
    await expectCall("previewPlan", "POST", "/api/v1/decisions/D-12/plan", { answer: { kind: "option", option: "B" }, note: null });
    await expectCall("recordOutcome", "POST", "/api/v1/decisions/D-12/outcome");
    await expectCall("confirmPlan", "POST", "/api/v1/decisions/D-12/actions/confirm", { expectedVersion: 5 });
    await expectCall("actions", "GET", "/api/v1/decisions/D-12/actions");
    await expectCall("defer", "POST", "/api/v1/decisions/D-12/defer");
    await expectCall("resume", "POST", "/api/v1/decisions/D-12/resume");
    await expectCall("withdraw", "POST", "/api/v1/decisions/D-12/withdraw");
    await expectCall("replace", "POST", "/api/v1/decisions/D-12/replace");
    await expectCall("notADecision", "POST", "/api/v1/decisions/D-12/not-a-decision");
    await expectCall("requestRegrade", "POST", "/api/v1/decisions/D-12/regrade");
    await expectCall("comment", "POST", "/api/v1/decisions/D-12/comments", { text: "Looks right." });
    await expectCall("events", "GET", "/api/v1/events?kind=decided&person=sam");
    await expectCall("inbox", "GET", "/api/v1/inbox?state=new");
    await expectCall("confirmDraft", "POST", "/api/v1/inbox/i1/confirm", { filing: null });
    await expectCall("dismissDraft", "POST", "/api/v1/inbox/i1/dismiss", { reason: "Duplicate" });
    await expectCall("people", "GET", "/api/v1/people");
    await expectCall("addPerson", "POST", "/api/v1/people", { login: "ana" });
    await expectCall("removePerson", "DELETE", "/api/v1/people/ana");
    await expectCall("devices", "GET", "/api/v1/devices");
    await expectCall("createDevice", "POST", "/api/v1/devices", { name: "Mac" });
    await expectCall("revokeDevice", "DELETE", "/api/v1/devices/d1");
    await expectCall("whoAmI", "GET", "/api/v1/me");
  });

  it("should list Needs me as the viewer's decisions waiting for them, in importance order", async () => {
    const { fetch, sent } = fakeFetch((s) => (s.url === "/api/v1/me" ? ok({ login: "sam", admin: false, device: null }) : ok({ items: [], nextCursor: null })));
    await createHttpDecisionsApi({ fetch, eventSource: null }).needsMe();
    expect(sent.map((s) => s.url)).toEqual(["/api/v1/me", "/api/v1/decisions?decider=sam&status=needsYou&order=importance&limit=200"]);
  });

  it("should give actions no queue reason, which the service does not know", async () => {
    const action = { id: "a1", state: { state: "planned" } };
    const { fetch } = fakeFetch(() => ok({ actions: [action] }));
    expect(await createHttpDecisionsApi({ fetch, eventSource: null }).actions("D-1")).toEqual([{ action, queuedReason: null }]);
  });

  it("should read the service's error body", async () => {
    const body = { code: "invalid_input", message: "2 things need fixing.", problems: [{ field: "question", message: "Empty." }], currentVersion: null, retryAfterSeconds: null };
    const { fetch } = fakeFetch(() => ({ status: 422, body: JSON.stringify(body) }));
    const error = await createHttpDecisionsApi({ fetch, eventSource: null })
      .file({ key: "ui-key-0001", filing: FILING, thread: null })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "invalid_input", problems: [{ field: "question", message: "Empty." }] });
  });

  it("should make an error from the status when the body is not core's", () => {
    expect(httpError(409, JSON.stringify({ code: "version_conflict", message: "Changed.", currentVersion: 7 }))).toMatchObject({
      code: "version_conflict",
      currentVersion: 7,
    });
    expect(httpError(401, "")).toMatchObject({ code: "unauthorized" });
    expect(httpError(404, "<html>")).toMatchObject({ code: "not_found" });
    expect(httpError(429, "")).toMatchObject({ code: "rate_limited" });
    expect(httpError(502, "<html>Bad Gateway</html>")).toMatchObject({ code: "unavailable", message: "The decisions service answered 502." });
  });

  it("should say the service could not be reached when the request fails", async () => {
    const fetch = vi.fn(async () => {
      throw new TypeError("Failed to fetch");
    }) as unknown as typeof globalThis.fetch;
    const error = await createHttpDecisionsApi({ fetch, eventSource: null })
      .read("D-1")
      .catch((e: unknown) => e);
    expect(error).toMatchObject({ code: "unavailable", message: UNREACHABLE_MESSAGE });
  });

  it("should tell the connection's state from who the service says the viewer is", async () => {
    const signedIn = fakeFetch(() => ok({ login: "sam", admin: true, device: null }));
    expect(await createHttpDecisionsApi({ fetch: signedIn.fetch, eventSource: null, baseUrl: "https://d.example" }).connection()).toEqual({
      address: "https://d.example",
      state: "connected",
      login: "sam",
      message: null,
    });
    const signedOut = fakeFetch(() => ({ status: 401, body: "" }));
    expect(await createHttpDecisionsApi({ fetch: signedOut.fetch, eventSource: null }).connection()).toMatchObject({ state: "signedOut", login: null });
    const down = vi.fn(async () => {
      throw new TypeError("offline");
    }) as unknown as typeof globalThis.fetch;
    expect(await createHttpDecisionsApi({ fetch: down, eventSource: null }).connection()).toMatchObject({ state: "unreachable" });
  });

  it("should send people to sign in at /auth/login, and refuse what only the app does", async () => {
    const { fetch, sent } = fakeFetch(() => ok());
    const api = createHttpDecisionsApi({ fetch, eventSource: null });
    expect(api.signInUrl).toBe("/auth/login");
    expect(api.features).toEqual({ restricted: false, followUp: false, goals: false, runner: false, connectionSettings: false });
    for (const refused of [api.askFollowUp("D-1", { text: "x" }), api.goals(), api.moveToTeam("L-1", { expectedVersion: 1 }), api.signIn("t"), api.setRunnerSettings(RUNNER)]) {
      await expect(refused).rejects.toMatchObject({ code: "not_allowed" });
    }
    expect(sent).toEqual([]);
  });

  it("should follow the change stream", async () => {
    const sources: FakeSource[] = [];
    class FakeSource {
      listeners = new Map<string, (e: MessageEvent<string>) => void>();
      closed = false;
      constructor(public url: string) {
        sources.push(this);
      }
      addEventListener(name: string, cb: (e: MessageEvent<string>) => void) {
        this.listeners.set(name, cb);
      }
      removeEventListener(name: string) {
        this.listeners.delete(name);
      }
      close() {
        this.closed = true;
      }
    }
    const { fetch } = fakeFetch(() => ok());
    const seen: DecisionsChange[] = [];
    const stop = await createHttpDecisionsApi({ fetch, eventSource: FakeSource as unknown as new (url: string) => EventSource }).onChange((c) =>
      seen.push(c),
    );
    expect(sources[0].url).toBe("/api/v1/stream");
    const change = { subject: "decision", seq: 3, at: "2026-12-16T12:00:00Z", decision: "D-1", version: 2, change: "decided" };
    sources[0].listeners.get("change")!({ data: JSON.stringify(change) } as MessageEvent<string>);
    sources[0].listeners.get("change")!({ data: "not json" } as MessageEvent<string>);
    expect(seen).toEqual([change]);
    stop();
    expect(sources[0].closed).toBe(true);
  });
});

describe("toDecisionsError", () => {
  it("should read an error body as an object or as JSON text, and anything else as unavailable", () => {
    expect(toDecisionsError({ code: "not_found", message: "No D-9." })).toMatchObject({ code: "not_found", message: "No D-9.", problems: [] });
    expect(toDecisionsError(JSON.stringify({ code: "not_the_decider", message: "Only sam." }))).toMatchObject({ code: "not_the_decider" });
    expect(toDecisionsError("The local store could not be read.")).toMatchObject({ code: "unavailable", message: "The local store could not be read." });
    expect(toDecisionsError(new Error("boom"))).toMatchObject({ code: "unavailable", message: "boom" });
    expect(toDecisionsError({ code: "made_up", message: "x" })).toMatchObject({ code: "unavailable" });
  });
});
