// Chooses the Decisions area's backend at start-up. The app: Tauri inside the
// app window, the mock in a plain browser (`npm run dev`), where
// `?decisionsState=signedOut|unreachable|empty|loading` starts it in that
// state. The web page builds its HTTP backend itself (`web/main.tsx`).

import { createTauriDecisionsApi, isTauri, type DecisionsApi } from "./api";
import { createMockDecisionsApi, type MockDecisionsState } from "./mock/mockApi";
import { devParam } from "../mock/devParams";

const STATES: readonly MockDecisionsState[] = ["signedOut", "unreachable", "empty", "loading"];

export function createAppDecisionsApi(): DecisionsApi {
  if (isTauri()) return createTauriDecisionsApi();
  const state = devParam("decisionsState");
  return createMockDecisionsApi({ state: STATES.find((s) => s === state) });
}
