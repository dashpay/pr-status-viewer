// Small marks used across the Decisions area. Each says its state in words;
// colour only repeats it.

import type { Level, Status } from "../types";
import { LEVEL_LABEL, RESTRICTED_LABEL, statusText } from "../lib/text";
import "./Marks.css";

/** "Critical", "High", "Medium", "Low", in the pill style. */
export function LevelPill({ level, overridden = false }: { level: Level; overridden?: boolean }) {
  return (
    <span className={`pill dl-level ${level}`} title={overridden ? "Importance set by hand" : "Importance by the rules"}>
      {LEVEL_LABEL[level]}
      {overridden && <span className="sr-only">, set by hand</span>}
    </span>
  );
}

/** The "cannot be undone" mark. */
export function IrreversibleMark() {
  return (
    <span className="dl-tag dl-irreversible" title="Cannot be undone: recording an answer asks you to confirm in words">
      Cannot be undone
    </span>
  );
}

/** "Only on this Mac": a restricted decision, never shared. */
export function RestrictedTag() {
  return (
    <span className="dl-tag dl-restricted" title="Kept only on this computer. Never sent to the team's service.">
      {RESTRICTED_LABEL}
    </span>
  );
}

/** A grade from A to F, with its meaning for screen readers. */
export function LetterBadge({ letter, label }: { letter: string; label?: string }) {
  return (
    <span className={`dl-letter grade-${letter.toLowerCase()}`} title={label ?? `Grade ${letter}`}>
      <span aria-hidden="true">{letter}</span>
      <span className="sr-only">{label ?? `Grade ${letter}`}</span>
    </span>
  );
}

/** Where the decision stands, in words. */
export function StatusPill({ status }: { status: Status }) {
  return <span className={`dl-status ${status.state}`}>{statusText(status)}</span>;
}
