// The Decisions area's dialogs that can open from anywhere (the sidebar, the
// command palette, the inbox, a list's bar): New decision, New expectation,
// Ask a question, New epic, a roadmap category's form, Bring in a meeting, and
// Settings.

import { useDecisions } from "../state/store";
import { NewDecisionDialog } from "./NewDecisionDialog";
import { NewExpectationDialog } from "./NewExpectationDialog";
import { AskQuestionDialog } from "./AskQuestionDialog";
import { CategoryDialog, NewEpicDialog } from "./EpicDialogs";
import { SettingsDialog } from "./SettingsDialog";
import { BringInMeetingDialog } from "./BringInMeetingDialog";

export function DecisionsDialogs() {
  const dialog = useDecisions((s) => s.dialog);
  const setDialog = useDecisions((s) => s.setDialog);
  const close = () => setDialog(null);
  if (!dialog) return null;
  switch (dialog.kind) {
    case "new":
      return <NewDecisionDialog draft={dialog.draft} onClose={close} />;
    case "newExpectation":
      // Keyed by the parent, so a form for another one starts empty.
      return <NewExpectationDialog key={dialog.parent?.expectation.id ?? "new"} parent={dialog.parent} onClose={close} />;
    case "askQuestion":
      return <AskQuestionDialog onClose={close} />;
    case "newEpic":
      return <NewEpicDialog category={dialog.category} onClose={close} />;
    case "category":
      // Keyed by the category, so a form for another one starts with its own words.
      return <CategoryDialog key={dialog.category?.name ?? "new"} category={dialog.category} onClose={close} />;
    case "bringInMeeting":
      return <BringInMeetingDialog onClose={close} />;
    case "settings":
      return <SettingsDialog onClose={close} />;
  }
}
