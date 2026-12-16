// The fields of one option, for the new-decision form and "Add an option":
// title, what it means, pros and cons (one a line), what happens next,
// effort, and whether it can be undone. Problems the backend found are shown
// beside the field they name.

import { useId } from "react";
import type { DecisionOption, OptionEffort, Problem } from "../types";
import { EFFORT_LABEL } from "../lib/text";
import "./OptionFields.css";

/** An option as typed: pros and cons are one per line. */
export interface OptionDraft {
  id: string;
  title: string;
  whatItMeans: string;
  pros: string;
  cons: string;
  whatHappensNext: string;
  effort: OptionEffort;
  canBeUndone: boolean;
}

export function emptyOption(id: string): OptionDraft {
  return { id, title: "", whatItMeans: "", pros: "", cons: "", whatHappensNext: "", effort: "small", canBeUndone: true };
}

export function optionDraftFrom(option: DecisionOption): OptionDraft {
  return { ...option, pros: option.pros.join("\n"), cons: option.cons.join("\n") };
}

const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

export function optionFromDraft(draft: OptionDraft): DecisionOption {
  return {
    id: draft.id.trim(),
    title: draft.title.trim(),
    whatItMeans: draft.whatItMeans.trim(),
    pros: lines(draft.pros),
    cons: lines(draft.cons),
    whatHappensNext: draft.whatHappensNext.trim(),
    effort: draft.effort,
    canBeUndone: draft.canBeUndone,
    source: "filer",
  };
}

/** The next free option id: A, B, C… then A1, B1… */
export function nextOptionId(taken: string[]): string {
  const used = new Set(taken.map((t) => t.toUpperCase()));
  for (let round = 0; ; round++) {
    for (let c = 0; c < 26; c++) {
      const id = `${String.fromCharCode(65 + c)}${round === 0 ? "" : round}`;
      if (!used.has(id)) return id;
    }
  }
}

/** The message for one field of an option: `options[1].title`, or `option.title` when there is one option. */
export function optionProblem(problems: Problem[], index: number | null, field: string): string | null {
  const hit = problems.find((p) =>
    index == null ? new RegExp(`^(?:option|options\\[\\d+\\])\\.${field}(?:\\[|$)`).test(p.field) : p.field.startsWith(`options[${index}].${field}`),
  );
  return hit?.message ?? null;
}

export function OptionFields({
  value,
  onChange,
  problems,
  index,
}: {
  value: OptionDraft;
  onChange(next: OptionDraft): void;
  problems: Problem[];
  /** Where the option sits in a filing, to match `options[i]` problems; null for a lone option. */
  index: number | null;
}) {
  const base = useId();
  const set = <K extends keyof OptionDraft>(key: K, v: OptionDraft[K]) => onChange({ ...value, [key]: v });
  const field = (name: keyof OptionDraft, label: string, input: "input" | "area", hint?: string) => {
    const id = `${base}-${name}`;
    const problem = optionProblem(problems, index, name);
    const describedBy = [hint ? `${id}-hint` : null, problem ? `${id}-problem` : null].filter(Boolean).join(" ") || undefined;
    const common = {
      id,
      className: "input",
      value: value[name] as string,
      "aria-invalid": problem ? true : undefined,
      "aria-describedby": describedBy,
    };
    return (
      <div className="dl-field">
        <label className="dialog-label" htmlFor={id}>
          {label}
        </label>
        {input === "input" ? (
          <input {...common} onChange={(e) => set(name, e.target.value as never)} />
        ) : (
          <textarea {...common} rows={2} onChange={(e) => set(name, e.target.value as never)} />
        )}
        {hint && (
          <span className="dl-field__hint dim" id={`${id}-hint`}>
            {hint}
          </span>
        )}
        {problem && (
          <span className="dialog-error" id={`${id}-problem`}>
            {problem}
          </span>
        )}
      </div>
    );
  };
  const effortId = `${base}-effort`;
  const idProblem = optionProblem(problems, index, "id");
  return (
    <div className="dl-option-fields">
      {field("title", "Title", "input")}
      {idProblem && <span className="dialog-error">{idProblem}</span>}
      {field("whatItMeans", "What it means", "area")}
      <div className="dl-field-row">
        {field("pros", "Pros", "area", "One a line")}
        {field("cons", "Cons", "area", "One a line")}
      </div>
      {field("whatHappensNext", "What happens next if it is chosen", "area")}
      <div className="dl-field-row">
        <div className="dl-field">
          <label className="dialog-label" htmlFor={effortId}>
            Effort
          </label>
          <select id={effortId} className="input" value={value.effort} onChange={(e) => set("effort", e.target.value as OptionEffort)}>
            {(Object.keys(EFFORT_LABEL) as OptionEffort[]).map((k) => (
              <option key={k} value={k}>
                {EFFORT_LABEL[k]}
              </option>
            ))}
          </select>
        </div>
        <label className="dl-check">
          <input type="checkbox" checked={value.canBeUndone} onChange={(e) => set("canBeUndone", e.target.checked)} />
          <span>Can be undone later</span>
        </label>
      </div>
    </div>
  );
}
