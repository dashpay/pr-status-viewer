import { describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { render, screen } from "@testing-library/react";
import { DecisionsError } from "../api";
import { createMockDecisionsApi } from "../mock/mockApi";
import { CHANGED_NOTICE, createDecisionsStore, dayBound, useDecisions } from "./store";

async function loaded(options: Parameters<typeof createMockDecisionsApi>[0] = {}) {
  const api = createMockDecisionsApi({ latencyMs: 0, ...options });
  const store = createDecisionsStore(api, { mode: options.mode ?? "app" });
  const stop = await store.getState().init();
  // The inbox and the runner settings load a turn later.
  await new Promise((r) => setTimeout(r, 0));
  return { api, store, stop };
}

describe("the decisions store", () => {
  it("should load who the viewer is, Needs me, the open decisions, the inbox and the runner", async () => {
    const { store } = await loaded();
    const s = store.getState();
    expect(s.status).toBe("ready");
    expect(s.me?.login).toBe("QuantumExplorer");
    expect(s.connection?.state).toBe("connected");
    expect(s.needsMe.map((v) => v.decision.id)[0]).toBe("D-15");
    expect(s.open.every((v) => ["draft", "grading", "needsYou", "deferred"].includes(v.decision.status.state))).toBe(true);
    expect(s.inbox).toHaveLength(3);
    expect(s.runner).toEqual({ enabled: false, maxStartsPerDay: 5, gradeNewDecisions: true });
  });

  it("should read a decision again when the backend says it changed, and the inbox on an inbox change", async () => {
    const { api, store } = await loaded();
    await store.getState().load("D-12");
    const read = vi.spyOn(api, "read");
    const inbox = vi.spyOn(api, "inbox");
    api.simulateEdit("D-12");
    await vi.waitFor(() => expect(store.getState().views["D-12"].decision.version).toBe(5));
    expect(read).toHaveBeenCalledWith("D-12");
    await api.dismissDraft("i1", { reason: "Duplicate" });
    await vi.waitFor(() => expect(inbox).toHaveBeenCalled());
    await vi.waitFor(() => expect(store.getState().inbox.map((d) => d.id)).toEqual(["i3", "i2"]));
  });

  it("should say once that a decision changed when an edit loses to someone else's, and show the new version", async () => {
    const { api, store } = await loaded();
    await store.getState().load("D-12");
    api.simulateEdit("D-12", false);
    const error = await store
      .getState()
      .defer("D-12", 4, { kind: "event", name: "the release" })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "version_conflict", currentVersion: 5 });
    expect(store.getState().notices["D-12"]).toBe(CHANGED_NOTICE);
    expect(store.getState().views["D-12"].decision.version).toBe(5);
    // The next edit, against what is shown, goes through and clears the notice.
    await store.getState().defer("D-12", 5, { kind: "event", name: "the release" });
    expect(store.getState().notices["D-12"]).toBeUndefined();
    expect(store.getState().views["D-12"].decision.status.state).toBe("deferred");
  });

  it("should show a dismissed draft gone at once, and bring it back if the backend refuses", async () => {
    const { api, store } = await loaded();
    const draft = store.getState().inbox[0];
    let refuse: (e: unknown) => void = () => undefined;
    api.dismissDraft = () => new Promise((_, reject) => (refuse = reject));
    const pending = store.getState().dismissDraft(draft, "Duplicate");
    expect(store.getState().inbox.map((d) => d.id)).not.toContain(draft.id);
    refuse({ code: "unavailable", message: "The service did not answer." });
    await expect(pending).rejects.toMatchObject({ code: "unavailable" });
    expect(store.getState().inbox.map((d) => d.id)).toContain(draft.id);
  });

  it("should switch the runner at once, and back if the backend refuses", async () => {
    const { api, store } = await loaded();
    api.setRunnerSettings = async () => {
      throw new DecisionsError({ code: "invalid_input", message: "No." });
    };
    const before = store.getState().runner;
    await expect(store.getState().setRunner({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true })).rejects.toMatchObject({ code: "invalid_input" });
    expect(store.getState().runner).toEqual(before);
  });

  it("should keep no device token after signing in", async () => {
    const { store } = await loaded({ state: "signedOut" });
    expect(store.getState().connection?.state).toBe("signedOut");
    await store.getState().signIn("dt_live_SECRET_VALUE");
    expect(store.getState().connection?.state).toBe("connected");
    expect(JSON.stringify(store.getState())).not.toContain("SECRET_VALUE");
  });

  it("should still list decisions only on this Mac while the team's service is out of reach", async () => {
    const { store } = await loaded({ state: "unreachable" });
    expect(store.getState().status).toBe("ready");
    expect(store.getState().connection?.state).toBe("unreachable");
    expect(store.getState().needsMe.map((v) => v.decision.id)).toEqual(["L-3"]);
  });

  it("should say the web page is signed out when the service refuses it", async () => {
    const { store } = await loaded({ mode: "web", state: "signedOut" });
    expect(store.getState().status).toBe("error");
    expect(store.getState().connection?.state).toBe("signedOut");
  });

  it("should be inert where no provider wires the area in", () => {
    function Probe() {
      return createElement("span", null, useDecisions((s) => (s.enabled ? "on" : "off")));
    }
    render(createElement(Probe));
    expect(screen.getByText("off")).toBeInTheDocument();
  });
});

describe("dayBound", () => {
  it("should turn a day into the start of it, or the end of it, in local time", () => {
    expect(dayBound("2026-12-16", false)).toBe(new Date(2026, 11, 16).toISOString());
    expect(dayBound("2026-12-16", true)).toBe(new Date(2026, 11, 17).toISOString());
    expect(dayBound("", false)).toBeNull();
    expect(dayBound("16/12/2026", false)).toBeNull();
  });
});
