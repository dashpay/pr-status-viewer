// Meetings: the viewer's own meetings and the drafts a thread made of them,
// kept in the team's service and seen by nobody else.
//
// A switch between the meetings with drafts that wait for the viewer and all
// of them. In the desktop app (not on a phone), "Bring in a meeting" and,
// under the list, the meetings whose text is on this computer before a thread
// drafts them.
//
// When the team's service is not connected the list says so in one line.

import { useEffect, useMemo } from "react";
import { MEETINGS_NEED_SERVICE, useDecisions } from "../state/store";
import { useOpenMeeting } from "../useNav";
import { MEETINGS } from "../nav";
import { countText } from "../lib/text";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import type { MeetingView } from "../types";
import { MeetingRow } from "./MeetingRow";
import { MeetingQueue } from "./MeetingQueue";
import { EmptyLine, FoldSection, onRowKeys, Toolbar } from "./ListParts";
import "./Meetings.css";

interface Section {
  key: string;
  title: string;
  rows: MeetingView[];
}

/** The parts of the list, each only when it has rows: the meetings with drafts that wait, then the rest. */
export function meetingSections(items: MeetingView[]): Section[] {
  const sections: Section[] = [
    { key: "waiting", title: "Waiting for you", rows: items.filter((v) => v.newDrafts > 0) },
    { key: "settled", title: "Nothing waiting", rows: items.filter((v) => v.newDrafts === 0) },
  ];
  return sections.filter((s) => s.rows.length > 0);
}

export function Meetings() {
  const list = useDecisions((s) => s.meetingList);
  const load = useDecisions((s) => s.loadMeetings);
  const canBringIn = useDecisions((s) => s.features.bringInMeeting);
  const setDialog = useDecisions((s) => s.setDialog);
  const isPhone = useIsPhone();
  const openMeeting = useOpenMeeting();
  const now = useNow();
  // Bringing in and the meetings on this computer act on this computer: the desktop app only.
  const desktop = canBringIn && !isPhone;

  useEffect(() => {
    void load();
  }, [load]);

  const sections = useMemo(() => meetingSections(list.items), [list.items]);
  const go = (id: string) => openMeeting(id, MEETINGS);
  const all = list.show === "all";

  let body;
  if (list.unavailable) body = <EmptyLine>{MEETINGS_NEED_SERVICE}</EmptyLine>;
  else if (list.error) body = <EmptyLine>{list.error}</EmptyLine>;
  else if (!list.loaded || (list.loading && list.items.length === 0)) body = <EmptyLine>Loading meetings…</EmptyLine>;
  else if (list.items.length === 0) {
    body = <EmptyLine>{all ? "You have not brought in a meeting yet." : "No meeting has drafts waiting for you."}</EmptyLine>;
  } else {
    body = sections.map((section) => (
      <FoldSection key={section.key} title={section.title} count={section.rows.length} folded={false}>
        {section.rows.map((view) => (
          <MeetingRow key={view.meeting.id} view={view} now={now} onOpen={go} />
        ))}
      </FoldSection>
    ));
  }

  return (
    <section className="dl-screen" aria-label="Meetings" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          desktop ? (
            <button type="button" className="btn" onClick={() => setDialog({ kind: "bringInMeeting" })}>
              Bring in a meeting
            </button>
          ) : undefined
        }
      >
        <div className="seg mt-list__seg" role="group" aria-label="Which meetings">
          <button type="button" aria-pressed={!all} onClick={() => void load("open")}>
            Waiting for you
          </button>
          <button type="button" aria-pressed={all} onClick={() => void load("all")}>
            All
          </button>
        </div>
        {list.loaded && !list.unavailable && !list.error && (
          <span className="dim">{all ? countText(list.items.length, "meeting", "meetings") : `${countText(list.items.length, "meeting", "meetings")} with drafts waiting`}</span>
        )}
      </Toolbar>
      {body}
      {desktop && <MeetingQueue />}
    </section>
  );
}
