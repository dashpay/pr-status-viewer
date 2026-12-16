// What a decision blocks, what it waits on, and the decisions it must agree
// with. Pull requests are drawn as the pull request lists draw them when the
// app has them; everything else is a line of plain words.

import { useState } from "react";
import type { Decision, Link } from "../types";
import { githubUrl, linkTargetText } from "../lib/text";
import { useDecisions } from "../state/store";
import { ExternalLink, PrLine } from "./PrLine";
import "./LinksPanel.css";

interface LinksPanelProps {
  decision: Decision;
  onOpenDecision(id: string): void;
  /** The viewer may remove links (the decider or whoever filed it). */
  canEdit: boolean;
}

const STATE_TEXT = { open: "open", merged: "merged", closed: "closed" } as const;

export function LinksPanel({ decision, onOpenDecision, canEdit }: LinksPanelProps) {
  const blocks = decision.links.filter((l) => l.direction === "blocks");
  const waitsOn = decision.links.filter((l) => l.direction === "blockedBy");
  return (
    <>
      <section className="dl-section" aria-labelledby="dl-blocks-title">
        <h3 className="dl-section__title" id="dl-blocks-title">
          What it blocks
        </h3>
        {blocks.length === 0 ? (
          <p className="dim dl-links__none">Nothing right now.</p>
        ) : (
          <LinkList decision={decision} links={blocks} onOpenDecision={onOpenDecision} canEdit={canEdit} />
        )}
      </section>
      {waitsOn.length > 0 && (
        <section className="dl-section" aria-labelledby="dl-waits-title">
          <h3 className="dl-section__title" id="dl-waits-title">
            What it waits on
          </h3>
          <LinkList decision={decision} links={waitsOn} onOpenDecision={onOpenDecision} canEdit={canEdit} />
        </section>
      )}
      {decision.linkedDecisions.length > 0 && (
        <section className="dl-section" aria-labelledby="dl-linked-title">
          <h3 className="dl-section__title" id="dl-linked-title">
            Must agree with
          </h3>
          <ul className="dl-links__plain">
            {decision.linkedDecisions.map((id) => (
              <li key={id}>
                <button type="button" className="dl-textlink mono" onClick={() => onOpenDecision(id)}>
                  {id}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

function LinkList({ decision, links, onOpenDecision, canEdit }: { decision: Decision; links: Link[]; onOpenDecision(id: string): void; canEdit: boolean }) {
  const removeLink = useDecisions((s) => s.removeLink);
  const [error, setError] = useState<string | null>(null);
  const prs = links.filter((l) => l.target.kind === "pullRequest");
  const others = links.filter((l) => l.target.kind !== "pullRequest");
  const remove = async (link: Link) => {
    setError(null);
    try {
      await removeLink(decision.id, decision.version, link.id);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <>
      {prs.length > 0 && (
        <div className="dl-links__prs">
          {prs.map((link) =>
            link.target.kind === "pullRequest" ? (
              <PrLine key={link.id} repo={link.target.repo} number={link.target.number} state={link.target.observed?.state ?? null} />
            ) : null,
          )}
        </div>
      )}
      {others.length > 0 && (
        <ul className="dl-links__plain">
          {others.map((link) => (
            <li key={link.id} className="dl-links__item">
              <LinkText link={link} onOpenDecision={onOpenDecision} />
              {canEdit && (
                <button
                  type="button"
                  className="btn ghost dl-links__remove"
                  aria-label={`Remove the link to ${linkTargetText(link.target)}`}
                  onClick={() => void remove(link)}
                >
                  Remove
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

function LinkText({ link, onOpenDecision }: { link: Link; onOpenDecision(id: string): void }) {
  const t = link.target;
  switch (t.kind) {
    case "issue":
    case "epic":
      return (
        <span>
          {t.kind === "epic" ? (t.release ? "Release epic " : "Epic ") : "Issue "}
          <ExternalLink href={githubUrl(t.repo, t.number, "issues")}>
            <span className="mono">
              {t.repo}#{t.number}
            </span>
          </ExternalLink>
          {t.kind === "epic" && t.nextStep && <span className="dim">, its next step</span>}
        </span>
      );
    case "decision":
      return (
        <span>
          Decision{" "}
          <button type="button" className="dl-textlink mono" onClick={() => onOpenDecision(t.decision)}>
            {t.decision}
          </button>
        </span>
      );
    case "pullRequest":
      return (
        <span>
          Pull request{" "}
          <ExternalLink href={githubUrl(t.repo, t.number, "pull")}>
            {t.repo}#{t.number}
          </ExternalLink>
          {t.observed && <span className="dim">, {STATE_TEXT[t.observed.state]}</span>}
        </span>
      );
    case "work":
      return (
        <span className="selectable">
          {t.started ? "Started as thread " : "Work not started yet: "}
          {t.started && <span className="mono">{t.started}</span>}
          {t.started ? `: ${t.brief.title}` : t.brief.title}
          <span className="dim">
            {" "}
            · {t.brief.t3Project}, from {t.brief.baseBranch}, {t.brief.model}
          </span>
        </span>
      );
    default:
      return <span className="selectable">{linkTargetText(t)}</span>;
  }
}
