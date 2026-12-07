import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { api } from "./api";
import { createAppStore, StoreProvider } from "./state/store";
import { DevStates } from "./mock/DevStates";
import "./styles/base.css";

const store = createAppStore(api);
void store.getState().init();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <StoreProvider store={store}>
      <App />
      {/* Dev aid: `?detail=`, `?sheet=`, `?palette=` open a state for screenshots. */}
      {import.meta.env.DEV && <DevStates />}
    </StoreProvider>
  </React.StrictMode>,
);
