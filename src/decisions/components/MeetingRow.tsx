// One of the viewer's meetings in a list: its title on the first line; its
// id, when it was held and where its text came from on the second; how many
// drafts wait, and when they expire, on the right. A press opens it.

import { memo } from "react";
import type { MeetingView } from "../types";
import { MEETING_SOURCE_LABEL, expiresText, waitingText } from "../lib/meetingText";
import { exactLocal } from "../../lib/format";
import "./DecisionRow.css";
import "./MeetingRow.css";

interface MeetingRowProps {
  view: MeetingView;
  now: number;
  onOpen(id: string): void;
}

function MeetingRowImpl({ view, now, onOpen }: MeetingRowProps) {
  const m = view.meeting;
  const waiting = view.newDrafts > 0;
  return (
    <button type="button" className="dl-row mt-row" data-dl-row={m.id} onClick={() => onOpen(m.id)}>
      <span className="dl-row__main">
        {/* The spaces between parts keep the row's accessible name readable; flex layout ignores them. */}
        <span className="dl-row__title">
          <span className="dl-row__question mt-row__title">{m.title}</span>
        </span>{" "}
        <span className="dl-row__sub">
          <span className="mono">{m.id}</span>
          <span> · Held {exactLocal(m.heldAt) ?? m.heldAt}</span>
          <span> · {MEETING_SOURCE_LABEL[m.source]}</span>
        </span>
      </span>{" "}
      <span className="dl-row__pick mt-row__waiting">
        <span className={waiting ? "mt-row__count" : "dim"}>{waitingText(view.newDrafts)}</span>
        {waiting && (
          <>
            {" "}
            <span className="dim">{expiresText(view.expiresAt, now)}</span>
          </>
        )}
      </span>
    </button>
  );
}

export const MeetingRow = memo(MeetingRowImpl);
