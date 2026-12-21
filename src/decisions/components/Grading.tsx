// The grading, in two parts: the picks (the grader's beside the author's,
// with "They disagree" when they do) near the top of the page, and the
// grader's reasoning further down: what it verified and where, what it could
// not, what would change its mind, conflicts with linked decisions, who
// graded and what it read.

import type { DecisionView, ReadAt } from "../types";
import { CONFIDENCE_LABEL, answerText, gradedOnText, letterOf } from "../lib/text";
import { exactLocal, relativeAgo } from "../../lib/format";
import { LetterBadge } from "./Marks";
import { ExternalLink } from "./PrLine";
import "./Grading.css";

export function Picks({ view }: { view: DecisionView }) {
  const d = view.decision;
  const grading = d.grading;
  const author = d.authorPick;
  const optionTitle = (id: string) => answerText({ kind: "option", option: id }, d);
  return (
    <section className="dl-section dl-picks" aria-labelledby="dl-picks-title">
      <h3 className="dl-section__title" id="dl-picks-title">
        Picks
      </h3>
      <div className="dl-picks__pair">
        <div className="dl-pick">
          <span className="dl-pick__who">The grader</span>
          {grading ? (
            <>
              <span className="dl-pick__choice">
                {optionTitle(grading.report.pick.option)}
                {letterOf(view, grading.report.pick.option) && (
                  <LetterBadge letter={letterOf(view, grading.report.pick.option)!} />
                )}
              </span>
              <span className="dl-pick__confidence">{CONFIDENCE_LABEL[grading.report.confidence]}</span>
              <p className="dl-pick__reason selectable">{grading.report.pick.reason}</p>
            </>
          ) : (
            <span className="dl-pick__none">Not graded yet</span>
          )}
        </div>
        <div className="dl-pick">
          <span className="dl-pick__who">The author</span>
          {author ? (
            <>
              <span className="dl-pick__choice">{optionTitle(author.option)}</span>
              <p className="dl-pick__reason selectable">{author.reason}</p>
            </>
          ) : (
            <span className="dl-pick__none">Filed without a pick</span>
          )}
        </div>
      </div>
      {view.picks === "disagree" && (
        <p className="dl-picks__disagree" role="note">
          <span aria-hidden="true">≠ </span>They disagree: the grader picks {grading?.report.pick.option}, the author picks {author?.option}.
        </p>
      )}
      {view.picks === "agree" && <p className="dl-picks__agree dim">They agree.</p>}
    </section>
  );
}

function readAtText(r: ReadAt): { text: string; url: string } {
  return r.kind === "commit"
    ? { text: `${r.repo} at ${r.commit.slice(0, 7)}`, url: `https://github.com/${r.repo}/commit/${r.commit}` }
    : { text: `${r.repo}#${r.number} at ${r.head.slice(0, 7)}`, url: `https://github.com/${r.repo}/pull/${r.number}` };
}

export function GradingDetails({ view, now, onOpenDecision }: { view: DecisionView; now: number; onOpenDecision(id: string): void }) {
  const grading = view.decision.grading;
  if (!grading) return null;
  const r = grading.report;
  return (
    <section className="dl-section dl-grading" aria-labelledby="dl-grading-title">
      <h3 className="dl-section__title" id="dl-grading-title">
        The grader's reasoning
      </h3>
      <p className="dl-grading__by dim">
        Graded by {grading.model} at {grading.effort} effort{gradedOnText(grading)},{" "}
        <span title={exactLocal(grading.gradedAt) ?? undefined}>{relativeAgo(grading.gradedAt, now)}</span>, in thread{" "}
        <span className="mono selectable">{grading.thread}</span>.
      </p>
      {r.verified.length > 0 && (
        <div className="dl-grading__block">
          <h4>Verified</h4>
          <ul>
            {r.verified.map((fact, i) => (
              <li key={i}>
                <span className="selectable">{fact.fact}</span>{" "}
                {fact.links.map((url, j) => (
                  <ExternalLink key={j} href={url} className="dl-grading__source">
                    {fact.links.length > 1 ? `Source ${j + 1}` : "Source"}
                  </ExternalLink>
                ))}
              </li>
            ))}
          </ul>
        </div>
      )}
      {r.unverified.length > 0 && (
        <div className="dl-grading__block">
          <h4>Could not verify</h4>
          <ul>
            {r.unverified.map((text, i) => (
              <li key={i} className="selectable">
                {text}
              </li>
            ))}
          </ul>
        </div>
      )}
      {r.wouldChangeMind.length > 0 && (
        <div className="dl-grading__block">
          <h4>What would change its mind</h4>
          <ul>
            {r.wouldChangeMind.map((text, i) => (
              <li key={i} className="selectable">
                {text}
              </li>
            ))}
          </ul>
        </div>
      )}
      {r.conflicts.length > 0 && (
        <div className="dl-grading__block dl-grading__conflicts">
          <h4>Conflicts with linked decisions</h4>
          <ul>
            {r.conflicts.map((c) => (
              <li key={c.decision}>
                <button type="button" className="dl-textlink mono" onClick={() => onOpenDecision(c.decision)}>
                  {c.decision}
                </button>
                : <span className="selectable">{c.explanation}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {grading.readAt.length > 0 && (
        <div className="dl-grading__block">
          <h4>Read at</h4>
          <ul>
            {grading.readAt.map((ref, i) => {
              const { text, url } = readAtText(ref);
              return (
                <li key={i}>
                  <ExternalLink href={url}>
                    <span className="mono">{text}</span>
                  </ExternalLink>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </section>
  );
}
