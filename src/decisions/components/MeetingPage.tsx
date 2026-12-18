// One of the viewer's meetings: its title, when it was held, where its text
// came from, how many drafts wait and when they expire; what the drafting
// thread said (plain text, never markup) and how many things it reported
// were not kept; then each draft, as a card with its actions. Only its owner
// ever sees it.
//
// Nothing here decides a rule. How many drafts wait, when they expire and
// which are expired are the backend's view; whether a proposal can be filed
// as it stands is its answer to Confirm.

import { useEffect, useId } from "react";
import { useDecisions } from "../state/store";
import type { MeetingView, RecordRef } from "../types";
import { MEETING_SOURCE_LABEL, expiresText, waitingText } from "../lib/meetingText";
import { exactLocal, relativeAgo } from "../../lib/format";
import { focusIsBusy, isDialogActive } from "../../lib/keys";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { MeetingDraftCard } from "./MeetingDraftCard";
import { PhoneScreen } from "./PhoneScreen";
import "./DecisionPage.css";
import "./MeetingPage.css";

interface MeetingPageProps {
  id: string;
  /** Where Back goes, in words: "Meetings". */
  backLabel: string;
  onBack(): void;
  /** Opens the record a confirmed draft became. */
  onOpenRecord(record: RecordRef): void;
}

export function MeetingPage({ id, backLabel, onBack, onOpenRecord }: MeetingPageProps) {
  const isPhone = useIsPhone();
  const load = useDecisions((s) => s.loadMeeting);
  const changes = useDecisions((s) => s.meetingChanges);
  const view = useDecisions((s) => s.meetings[id] ?? s.meetingList.items.find((v) => v.meeting.id === id));
  const missing = useDecisions((s) => s.meetingMissing[id]);

  // Read it when it opens, and again whenever one of the viewer's meetings changes.
  useEffect(() => {
    void load(id);
  }, [id, load, changes]);

  // Esc goes back, as on a decision's page, unless a dialog or a field has the keys.
  useEffect(() => {
    if (isPhone) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || isDialogActive() || focusIsBusy()) return;
      e.preventDefault();
      onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isPhone, onBack]);

  const body = view ? (
    <MeetingBody view={view} onOpenRecord={onOpenRecord} />
  ) : (
    <p className="dl-page__wait" role="status">
      {missing ?? "Loading the meeting…"}
    </p>
  );

  if (isPhone) {
    return (
      <PhoneScreen title={id} backLabel="Back" onBack={onBack}>
        {body}
      </PhoneScreen>
    );
  }
  return (
    <article className="dl-page" aria-label={`Meeting ${id}`}>
      <div className="dl-page__bar">
        <button type="button" className="btn ghost dl-page__back" onClick={onBack}>
          <span aria-hidden="true">‹ </span>
          {backLabel}
        </button>
      </div>
      {body}
    </article>
  );
}

function MeetingBody({ view, onOpenRecord }: { view: MeetingView; onOpenRecord(record: RecordRef): void }) {
  const m = view.meeting;
  const me = useDecisions((s) => s.me?.login ?? null);
  const notice = useDecisions((s) => s.meetingNotices[m.id]);
  const dismissNotice = useDecisions((s) => s.dismissMeetingNotice);
  const now = useNow();
  const notesId = useId();
  const draftsId = useId();

  return (
    <div className="dl-body mt-body">
      <header className="dl-head">
        <div className="dl-head__marks">
          <span className="mono dl-head__id selectable">{m.id}</span>
          <span className="dl-tag">{MEETING_SOURCE_LABEL[m.source]}</span>
        </div>
        <h2 className="dl-head__question selectable">{m.title}</h2>
        <dl className="dl-head__facts">
          <div>
            <dt>Held</dt>
            <dd>{exactLocal(m.heldAt) ?? m.heldAt}</dd>
          </div>
          <div>
            <dt>Brought in</dt>
            <dd title={exactLocal(m.createdAt) ?? undefined}>{relativeAgo(m.createdAt, now)}</dd>
          </div>
          <div>
            <dt>Drafts</dt>
            <dd>{waitingText(view.newDrafts)}</dd>
          </div>
          {view.newDrafts > 0 && (
            <div>
              <dt>Waiting drafts</dt>
              <dd title={exactLocal(view.expiresAt) ?? undefined}>{expiresText(view.expiresAt, now)}</dd>
            </div>
          )}
        </dl>
        <p className="mt-page__private dim">
          Only you see this meeting. Its text stayed on the computer it was drafted on; only these drafts and the words each came from are
          here. A draft not settled in 14 days expires, and what it said is erased.
        </p>
      </header>

      {notice && (
        <div className="dl-notice" role="status">
          <span>{notice}</span>
          <button type="button" className="btn ghost" onClick={() => dismissNotice(m.id)}>
            OK
          </button>
        </div>
      )}

      {(m.notes || m.skipped > 0) && (
        <section className="dl-section" aria-labelledby={notesId}>
          <h3 className="dl-section__title" id={notesId}>
            What the drafting thread said
          </h3>
          {/* Plain text from a thread, never markup. */}
          {m.notes && <p className="mt-page__notes selectable">{m.notes}</p>}
          {m.skipped > 0 && (
            <p className="dim mt-page__skipped">
              {m.skipped === 1
                ? "1 thing the drafting thread reported was not kept"
                : `${m.skipped} things the drafting thread reported were not kept`}
              : its words were not in the meeting text, or it was empty, too long or reported twice.
            </p>
          )}
        </section>
      )}

      <section className="dl-section" aria-labelledby={draftsId}>
        <h3 className="dl-section__title" id={draftsId}>
          Drafts
        </h3>
        {m.drafts.length === 0 ? (
          <p className="dim mt-page__none">The drafting thread found nothing to draft.</p>
        ) : (
          <div className="mt-page__drafts">
            {m.drafts.map((draft) => (
              <MeetingDraftCard key={draft.id} meeting={m} draft={draft} me={me} now={now} onOpenRecord={onOpenRecord} />
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
