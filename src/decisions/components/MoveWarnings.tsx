// What to look at before a local decision leaves this Mac: wording that
// suggests it is not public, the decisions it names that its new readers
// cannot open, and what does not go along. Worked out by the backend from
// this computer's register alone; nothing is sent to show it.

import { useEffect, useState } from "react";
import { useDecisions } from "../state/store";
import type { Decision, MoveWarnings as Warnings, Visibility } from "../types";
import "./MoveWarnings.css";

/** How many places are named before the rest are counted. */
const NAMED = 3;

function listed(items: string[]): string {
  const shown = items.slice(0, NAMED).join(", ");
  return items.length > NAMED ? `${shown} and ${items.length - NAMED} more` : shown;
}

/** The warnings as sentences. Wording that may not be public is said of the whole team only: a restricted decision is where such a thing belongs. */
export function warningLines(w: Warnings, to: Visibility): { key: string; text: string; strong: boolean }[] {
  const lines = [];
  if (to === "team" && w.securitySigns.length > 0) {
    const found = listed(w.securitySigns.map((s) => `“${s.words}” in ${s.place}`));
    lines.push({ key: "signs", text: `It may hold something that is not public: ${found}. Read it before everyone can.`, strong: true });
  }
  const named = [...new Set(w.mentions.map((m) => m.decision))];
  if (named.length > 0) lines.push({ key: "mentions", text: `Its text names ${listed(named)}, which not all of its new readers can open.`, strong: false });
  if (w.staysBehind.length > 0) lines.push({ key: "stays", text: `Does not go along: ${w.staysBehind.join(" ")}`, strong: false });
  return lines;
}

export function MoveWarnings({ decision, to }: { decision: Pick<Decision, "id" | "version">; to: Visibility }) {
  const previewMove = useDecisions((s) => s.previewMove);
  const { id, version } = decision;
  const [read, setRead] = useState<{ to: Visibility; warnings: Warnings | null } | null>(null);
  useEffect(() => {
    let current = true;
    previewMove(id, to).then(
      (warnings) => current && setRead({ to, warnings }),
      () => current && setRead({ to, warnings: null }),
    );
    return () => {
      current = false;
    };
  }, [previewMove, id, version, to]);
  if (read?.to !== to) return null;
  const lines = read.warnings
    ? warningLines(read.warnings, to)
    : [{ key: "unread", text: "Its text could not be checked for something that is not public. Read it yourself first.", strong: true }];
  if (lines.length === 0) return null;
  return (
    <ul className="mw" aria-label={`Before ${id} moves`}>
      {lines.map((line) => (
        <li key={line.key} className={line.strong ? "mw__line strong" : "mw__line"}>
          {line.text}
        </li>
      ))}
    </ul>
  );
}
