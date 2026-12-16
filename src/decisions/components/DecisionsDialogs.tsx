// The Decisions area's dialogs that can open from anywhere (the sidebar, the
// command palette, the inbox): New decision and Settings.

import { useDecisions } from "../state/store";
import { NewDecisionDialog } from "./NewDecisionDialog";
import { SettingsDialog } from "./SettingsDialog";

export function DecisionsDialogs() {
  const dialog = useDecisions((s) => s.dialog);
  const setDialog = useDecisions((s) => s.setDialog);
  const close = () => setDialog(null);
  if (!dialog) return null;
  return dialog.kind === "new" ? <NewDecisionDialog draft={dialog.draft} onClose={close} /> : <SettingsDialog onClose={close} />;
}
