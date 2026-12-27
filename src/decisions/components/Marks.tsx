// Small marks used across the Decisions area. Each says its state in words;
// colour only repeats it.

import type { DraftKind, EpicStateKind, Level, QuestionState, RoadmapSource, Standing, Status } from "../types";
import { CLOSED_BY_AGENT_TAG, LEVEL_LABEL, LOCAL_LABEL, READERS_TEXT, RESTRICTED_LABEL, statusText } from "../lib/text";
import { SET_BY_AGENT_TAG, STANDING_LABEL } from "../lib/expectationText";
import { QUESTION_STATE_LABEL } from "../lib/questionText";
import { DRAFT_KIND_LABEL } from "../lib/meetingText";
import { EPIC_STATE_LABEL, sourceTag } from "../lib/roadmapText";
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

/** "Restricted": kept in the team's service for its readers only. */
export function RestrictedTag() {
  return (
    <span className="dl-tag dl-restricted" title={READERS_TEXT.restricted.hint}>
      {RESTRICTED_LABEL}
    </span>
  );
}

/** "Only on this Mac": a local decision, never shared. */
export function LocalTag() {
  return (
    <span className="dl-tag dl-local" title="Kept only on this computer. Never sent to the team's service.">
      {LOCAL_LABEL}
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

/** How an expectation stands, in core's words: "On track", "At risk", "Late". */
export function StandingPill({ standing }: { standing: Standing }) {
  return <span className={`pill dl-standing ${standing}`}>{STANDING_LABEL[standing]}</span>;
}

/** "Answer overdue": it has waited on someone's answer for too long. */
export function AnswerOverdueTag() {
  return (
    <span className="dl-tag dl-overdue" title="It has waited on an answer for two days or more">
      Answer overdue
    </span>
  );
}

/** "Set by an agent": the person it is from did not write or see it. `title` says whose name it was set in. */
export function SetByAgentTag({ title }: { title: string }) {
  return (
    <span className="dl-tag dl-agent" title={title}>
      {SET_BY_AGENT_TAG}
    </span>
  );
}

/** "Closed by an agent": the decider did not close it themselves. `title` says whose name it was closed in. */
export function ClosedByAgentTag({ title }: { title: string }) {
  return (
    <span className="dl-tag dl-agent" title={title}>
      {CLOSED_BY_AGENT_TAG}
    </span>
  );
}

/** Where a question stands, in core's words: "Asked", "Asked back", "Answered", "Withdrawn". */
export function QuestionStatePill({ state }: { state: QuestionState["state"] }) {
  return <span className={`pill dl-qstate ${state}`}>{QUESTION_STATE_LABEL[state]}</span>;
}

/** Where an epic stands, in core's words: "Open", "Done", "Dropped". */
export function EpicStatePill({ state }: { state: EpicStateKind }) {
  return <span className={`pill dl-estate ${state}`}>{EPIC_STATE_LABEL[state]}</span>;
}

/** "Grouped automatically" on an epic the automatic grouping made, "From GitHub" on an imported one. Nothing on a person's. */
export function EpicSourceTag({ source }: { source: RoadmapSource }) {
  const tag = sourceTag(source);
  if (!tag) return null;
  const title =
    source.kind === "machine"
      ? "The automatic grouping made this epic. What a person sets by hand stays as they set it."
      : "Made from a GitHub epic issue. Since then it is the register's own record.";
  return (
    <span className={`dl-tag dl-esource ${source.kind}`} title={title}>
      {tag}
    </span>
  );
}

/** What a meeting's draft would become, in core's words: "Decision", "Expectation", "Question". */
export function DraftKindPill({ kind }: { kind: DraftKind }) {
  return <span className={`pill dl-dkind ${kind}`}>{DRAFT_KIND_LABEL[kind]}</span>;
}
