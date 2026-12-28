// Chooses the Decisions area's backend at start-up. The app: Tauri inside the
// app window, the mock in a plain browser (`npm run dev`), where
// `?decisionsState=signedOut|unreachable|empty|loading` starts it in that
// state. The web page builds its HTTP backend itself (`web/main.tsx`).
//
// The mock is only ever used in a plain browser, so it is loaded when it is
// first called, not with the app: its made-up data and its copy of core's
// rules stay out of the main chunk.

import { createTauriDecisionsApi, isTauri, type DecisionsApi, type DecisionsFeatures } from "./api";
import type { MockDecisionsOptions, MockDecisionsState } from "./mock/mockApi";
import { devParam } from "../mock/devParams";

const STATES: readonly MockDecisionsState[] = ["signedOut", "unreachable", "empty", "loading"];

/** What the mock offers as the app's backend: everything. A test holds it to the mock's own answer. */
export const MOCK_APP_FEATURES: DecisionsFeatures = {
  local: true,
  followUp: true,
  runner: true,
  connectionSettings: true,
  expectations: true,
  questions: true,
  prepareQuestion: true,
  taskExpectation: true,
  roadmap: true,
  groupRoadmap: true,
  meetings: true,
  bringInMeeting: true,
};

/**
 * The mock as the app's backend, loaded on its first call. What a caller
 * reads without waiting (`kind`, `features`, `signInUrl`) is what the mock
 * itself says; every call waits for the mock and is then the mock's own.
 */
export function createLazyMockDecisionsApi(options: MockDecisionsOptions = {}): DecisionsApi {
  let loading: Promise<DecisionsApi> | null = null;
  const mock = () => (loading ??= import("./mock/mockApi").then((m) => m.createMockDecisionsApi({ ...options, mode: "app" })));
  const known: Pick<DecisionsApi, "kind" | "features" | "signInUrl"> = { kind: "mock", features: MOCK_APP_FEATURES, signInUrl: null };
  return new Proxy(known as DecisionsApi, {
    get(target, key) {
      if (key in target) return target[key as keyof DecisionsApi];
      // Not a promise: something that awaits the backend itself gets it as it is.
      if (typeof key !== "string" || key === "then") return undefined;
      return async (...args: unknown[]) => {
        const api = await mock();
        const call = api[key as keyof DecisionsApi] as unknown as (...given: unknown[]) => unknown;
        return call.apply(api, args);
      };
    },
  });
}

export function createAppDecisionsApi(): DecisionsApi {
  if (isTauri()) return createTauriDecisionsApi();
  const state = devParam("decisionsState");
  return createLazyMockDecisionsApi({ state: STATES.find((s) => s === state) });
}
