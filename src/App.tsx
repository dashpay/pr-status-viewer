// Composition root. The shell session owns this file.
import { lazy, Suspense } from "react";
import { Shell } from "./components/shell/Shell";
import { PrTable } from "./components/table/PrTable";
import { CommandPalette } from "./components/palette/CommandPalette";
import { DecisionsBridge } from "./decisions/components/DecisionsBridge";
import { useDecisionsOpen } from "./decisions/useNav";
import { useDecisions } from "./decisions/state/store";

// The Decisions area's screens and dialogs load when first shown.
const DecisionsArea = lazy(() => import("./decisions/components/DecisionsArea").then((m) => ({ default: m.DecisionsArea })));
const DecisionsDialogs = lazy(() => import("./decisions/components/DecisionsDialogs").then((m) => ({ default: m.DecisionsDialogs })));

export default function App() {
  const decisionsOpen = useDecisionsOpen();
  const decisionsDialog = useDecisions((s) => s.dialog != null);
  return (
    <>
      <Shell>
        {decisionsOpen ? (
          <Suspense
            fallback={
              <span className="sr-only" role="status">
                Loading decisions…
              </span>
            }
          >
            <DecisionsArea />
          </Suspense>
        ) : (
          <PrTable />
        )}
      </Shell>
      <CommandPalette />
      {decisionsDialog && (
        <Suspense fallback={null}>
          <DecisionsDialogs />
        </Suspense>
      )}
      <DecisionsBridge />
    </>
  );
}
