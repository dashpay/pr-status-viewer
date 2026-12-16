// The Decisions web page: the area alone, on the HTTP backend of the
// decisions service that serves it, signed in with the service's cookie.
// No pull request lists, no runner switch, no restricted decisions. In a
// development browser, `decisions.html?mock=1` uses the mock backend instead
// (`&decisionsState=signedOut` and the rest work there too).

import React from "react";
import ReactDOM from "react-dom/client";
import type { Api } from "../../api";
import { createAppStore, StoreProvider } from "../../state/store";
import { createHttpDecisionsApi, type DecisionsApi } from "../api";
import { createDecisionsStore, DecisionsProvider } from "../state/store";
import { WebApp } from "./WebApp";
import "../../styles/base.css";

/** The app's own backend is not here; nothing on this page calls it. */
const NO_APP_BACKEND = new Proxy({} as Api, {
  get: () => () => Promise.reject(new Error("Not available on the web page.")),
});

async function backend(): Promise<DecisionsApi> {
  const params = new URLSearchParams(window.location.search);
  if (import.meta.env.DEV && params.get("mock") === "1") {
    const { createMockDecisionsApi } = await import("../mock/mockApi");
    const state = params.get("decisionsState");
    return createMockDecisionsApi({
      mode: "web",
      state: state === "signedOut" || state === "unreachable" || state === "empty" || state === "loading" ? state : undefined,
    });
  }
  return createHttpDecisionsApi();
}

async function start() {
  // The pull request screens are not on this page; their store only holds the Decisions screen.
  const app = createAppStore(NO_APP_BACKEND);
  const decisions = createDecisionsStore(await backend(), { mode: "web" });
  void decisions.getState().init();
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <StoreProvider store={app}>
        <DecisionsProvider store={decisions}>
          <WebApp />
        </DecisionsProvider>
      </StoreProvider>
    </React.StrictMode>,
  );
}

void start();
