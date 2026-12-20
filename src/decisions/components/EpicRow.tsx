// One epic on the Roadmap: where it stands, its title and who made it (when
// no person did) on the first line; its id, its project, its areas, how many
// issues and pull requests belong to it, how many of its items are done, and
// what is in its way, in plain words, on the second. An epic with nothing in its way says nothing about it. Beside the
// row: its GitHub issue as a link, with what was last seen of it there. A
// press on the row opens the epic.

import { memo } from "react";
import type { EpicView } from "../types";
import { areasText, belongsText, doneText, inTheWayText, issueText, lateText, observedParts } from "../lib/roadmapText";
import { githubUrl } from "../lib/text";
import { EpicSourceTag, EpicStatePill } from "./Marks";
import { ExternalLink } from "./PrLine";
import "./DecisionRow.css";
import "./EpicRow.css";

interface EpicRowProps {
  view: EpicView;
  onOpen(id: string): void;
}

function EpicRowImpl({ view, onOpen }: EpicRowProps) {
  const epic = view.epic;
  const belongs = belongsText(view.counts);
  const way = inTheWayText(view);
  const late = lateText(view);
  const seen = observedParts(epic.observed);
  // A service older than areas and progress sends neither.
  const areas = view.areas?.length ? areasText(view.areas) : null;
  const done = view.progress ? doneText(view.progress.all) : null;
  return (
    <div className="rm-row">
      <button type="button" className="dl-row rm-row__open" data-dl-row={epic.id} onClick={() => onOpen(epic.id)}>
        <span className="dl-row__main">
          {/* The spaces between parts keep the row's accessible name readable; flex layout ignores them. */}
          <span className="dl-row__title">
            <EpicStatePill state={epic.state.state} /> <span className="dl-row__question">{epic.title}</span>{" "}
            <EpicSourceTag source={epic.madeBy} />
          </span>{" "}
          <span className="dl-row__sub">
            <span className="mono">{epic.id}</span>
            {epic.project && <span> · {epic.project}</span>}
            {areas && <span className="rm-row__areas"> · {areas}</span>}
            {belongs && <span> · {belongs}</span>}
            {done && <span> · {done}</span>}
            {way && <span className="rm-row__way"> · {way}</span>}
            {late && <span className="rm-row__late"> · {late}</span>}
          </span>
        </span>
      </button>
      {epic.anchor && (
        <span className="rm-row__issue">
          <ExternalLink href={epic.observed?.url ?? githubUrl(epic.anchor.repo, epic.anchor.number, "issues")}>
            <span className="sr-only">GitHub issue</span> <span className="mono">{issueText(epic.anchor)}</span>
          </ExternalLink>
          {seen.length > 0 && <span className="dim rm-row__seen">{seen.join(" · ")}</span>}
        </span>
      )}
    </div>
  );
}

export const EpicRow = memo(EpicRowImpl);
