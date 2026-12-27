// One option of a decision: what it means, its pros and cons (the filer's,
// then the grader's), what happens next, effort, whether it can be undone,
// the grader's letter and its scores as labelled meters with the values
// always written out, grouped by how much each counts towards the letter,
// and the button that chooses it.

import type { DecisionOption, OptionGrade } from "../types";
import { EFFORT_LABEL, SCORE_WEIGHT_LABEL, scoreGroups } from "../lib/text";
import { LetterBadge } from "./Marks";
import "./OptionCard.css";

interface OptionCardProps {
  option: DecisionOption;
  grade: OptionGrade | undefined;
  letter: string | null;
  graderPick: boolean;
  authorPick: boolean;
  /** This option is the recorded answer. */
  chosen: boolean;
  /** Offer "Choose": only to the decider, while the decision waits for them. */
  onChoose?: () => void;
}

const SOURCE_TEXT: Record<DecisionOption["source"], string | null> = {
  filer: null,
  grader: "Added by the grader",
  person: "Proposed later",
};

export function OptionCard({ option, grade, letter, graderPick, authorPick, chosen, onChoose }: OptionCardProps) {
  const marks = [chosen && "Chosen", graderPick && "Grader's pick", authorPick && "Author's pick", SOURCE_TEXT[option.source]].filter(
    (m): m is string => typeof m === "string",
  );
  const titleId = `dl-option-${option.id}`;
  return (
    <article className={`dl-option${graderPick ? " grader" : ""}${chosen ? " chosen" : ""}`} aria-labelledby={titleId}>
      <header className="dl-option__head">
        <span className="dl-option__id mono">{option.id}</span>
        <h4 className="dl-option__title" id={titleId}>
          {option.title}
        </h4>
        {letter && <LetterBadge letter={letter} label={`The grader gives it ${letter}`} />}
      </header>
      {marks.length > 0 && (
        <p className="dl-option__marks">
          {marks.map((m) => (
            <span key={m} className={`dl-option__mark${m === "Chosen" ? " chosen" : ""}`}>
              {m}
            </span>
          ))}
        </p>
      )}
      <p className="dl-option__text selectable">{option.whatItMeans}</p>
      <Points label="Pros" items={option.pros} tone="pro" />
      <Points label="Cons" items={option.cons} tone="con" />
      {grade && (grade.pros.length > 0 || grade.cons.length > 0) && (
        <div className="dl-option__grader">
          <Points label="The grader's pros" items={grade.pros} tone="pro" />
          <Points label="The grader's cons" items={grade.cons} tone="con" />
        </div>
      )}
      <dl className="dl-option__facts">
        <div>
          <dt>What happens next</dt>
          <dd className="selectable">{option.whatHappensNext}</dd>
        </div>
        <div>
          <dt>Effort</dt>
          <dd>{EFFORT_LABEL[option.effort]}</dd>
        </div>
        <div>
          <dt>Can be undone</dt>
          <dd>{option.canBeUndone ? "Yes" : "No"}</dd>
        </div>
      </dl>
      {grade ? (
        <div className="dl-scores" role="group" aria-label={`Scores of option ${option.id}`}>
          {scoreGroups(grade.scores).map(({ weight, scores }) => (
            <div key={weight ?? "even"} className="dl-scores__group">
              {weight && <span className="dl-scores__weight">{SCORE_WEIGHT_LABEL[weight]}</span>}
              <ul className="dl-scores__list" aria-label={weight ? SCORE_WEIGHT_LABEL[weight] : undefined}>
                {scores.map(({ key, name, high, value }) => (
                  <li key={key} className="dl-score" title={`${name}: ${value} of 10 (${high})`}>
                    <span className="dl-score__name">{name}</span>
                    <span
                      className="meter dl-score__meter"
                      role="meter"
                      aria-label={name}
                      aria-valuemin={0}
                      aria-valuemax={10}
                      aria-valuenow={value}
                      aria-valuetext={`${value} out of 10`}
                    >
                      <span className="fill" style={{ width: `${value * 10}%` }} />
                    </span>
                    <span className="dl-score__value" aria-hidden="true">
                      {value}/10
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          ))}
          {grade.scores.longTerm === undefined && (
            <p className="dl-scores__note dim">Graded before long term value was scored. These six count the same.</p>
          )}
        </div>
      ) : (
        <p className="dl-option__ungraded dim">Not graded</p>
      )}
      {onChoose && (
        <button type="button" className={graderPick ? "btn primary dl-option__choose" : "btn dl-option__choose"} onClick={onChoose}>
          Choose {option.id}
        </button>
      )}
    </article>
  );
}

function Points({ label, items, tone }: { label: string; items: string[]; tone: "pro" | "con" }) {
  if (items.length === 0) return null;
  return (
    <div className={`dl-points ${tone}`}>
      <span className="dl-points__label">{label}</span>
      <ul>
        {items.map((item, i) => (
          <li key={i} className="selectable">
            <span className="dl-points__mark" aria-hidden="true">
              {tone === "pro" ? "+" : "−"}
            </span>
            {item}
          </li>
        ))}
      </ul>
    </div>
  );
}
