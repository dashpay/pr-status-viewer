// Test helpers: render part of the Decisions area around a mock-backed app
// store and decisions store, both loaded.
import { act, render } from "@testing-library/react";
import type { ReactNode } from "react";
import { createMockApi } from "../mock/mockApi";
import { createAppStore, StoreProvider, type AppStore } from "../state/store";
import type { AppInfo } from "../types";
import { createDecisionsStore, DecisionsProvider, type DecisionsStore } from "./state/store";
import { createMockDecisionsApi, type MockDecisionsApi, type MockDecisionsOptions } from "./mock/mockApi";
import type { DecisionScreen } from "./nav";

export const DESKTOP: AppInfo = { platform: "desktop", canRun: true, githubSignIn: false };
export const PHONE: AppInfo = { platform: "phone", canRun: false, githubSignIn: false };

export interface Rendered {
  app: AppStore;
  decisions: DecisionsStore;
  api: MockDecisionsApi;
}

export async function renderDecisions(
  ui: ReactNode,
  {
    mock = {},
    api = createMockDecisionsApi({ latencyMs: 0, ...mock }),
    appInfo = DESKTOP,
    screen,
    initApp = true,
  }: { mock?: MockDecisionsOptions; api?: MockDecisionsApi; appInfo?: AppInfo; screen?: DecisionScreen; initApp?: boolean } = {},
): Promise<Rendered> {
  const app = createAppStore(createMockApi({ latencyMs: 0, appInfo }));
  const decisions = createDecisionsStore(api, { mode: mock.mode ?? "app" });
  if (screen) app.setState({ decisionScreen: screen });
  render(
    <StoreProvider store={app}>
      <DecisionsProvider store={decisions}>{ui}</DecisionsProvider>
    </StoreProvider>,
  );
  await act(async () => {
    if (initApp) await app.getState().init();
    await decisions.getState().init();
  });
  // appInfo arrives a turn after init.
  await act(async () => {
    await Promise.resolve();
  });
  return { app, decisions, api };
}
