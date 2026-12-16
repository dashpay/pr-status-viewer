// The Decisions web page: the screens of `src/decisions/` alone, for the
// decisions service to serve to teammates in a browser (`decisions.html`,
// `src/decisions/web/main.tsx`). `npm run build:decisions-web` writes it to
// `dist-decisions-web/`. Asset paths are relative, so the service can serve
// it under any path, and nothing is inlined (no inline script, no data:
// asset), so it works under a strict Content-Security-Policy.
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  base: "./",
  build: {
    outDir: "dist-decisions-web",
    emptyOutDir: true,
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    rolldownOptions: {
      input: { decisions: fileURLToPath(new URL("./decisions.html", import.meta.url)) },
    },
  },
});
