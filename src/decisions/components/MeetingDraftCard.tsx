// One draft of a meeting. A new one: its kind in words, what it proposes (the
// text, the detail, who as the register knows them or the name the meeting
// used, by when, the options, the project), the words it came from with who
// said them, who the record is filed as, and three actions: Confirm (or
// "Complete and confirm" for a decision, which always needs its options
// written out), Edit and Discard. A settled one says only what became of it:
// "Confirmed as E-7" with a link to that record, "Discarded" or "Expired".
//
// Whether a proposal can be filed as it stands is the backend's answer: a
// Confirm it refuses with `invalid_input` opens the completion form with what
// is missing.

import { useId, useState } from "react";
import { toDecisionsError } from "../api";
import { MEETINGS_NEED_SERVICE, needsTheService, useDecisions } from "../state/store";
import type { Meeting, MeetingDraft, Problem, RecordRef } from "../types";
import { DUE_LABEL, OPTIONS_LABEL, WHO_LABEL, confirmLabel, filedAsText, settledText, whoText } from "../lib/meetingText";
import { dayText } from "../lib/expectationText";
import { exactLocal, relativeAgo } from "../../lib/format";
import { DraftKindPill } from "./Marks";
import { DraftEditForm } from "./DraftEditForm";
import { CompleteDraftDialog, type OpenDraft } from "./CompleteDraftDialog";
// `dl-textlink`, a button that reads as a link.
import "./Grading.css";
import "./MeetingDraftCard.css";

interface MeetingDraftCardProps {
  meeting: Meeting;
  draft: MeetingDraft;
  me: string | null;
  now: number;
  onOpenRecord(record: RecordRef): void;
}

export function MeetingDraftCard({ meeting, draft, me, now, onOpenRecord }: MeetingDraftCardProps) {
  if (draft.state.state !== "new" || !draft.content) {
    return <SettledDraft draft={draft} now={now} onOpenRecord={onOpenRecord} />;
  }
  return <NewDraft meeting={meeting} draft={draft as OpenDraft} me={me} />;
}

function SettledDraft({ draft, now, onOpenRecord }: { draft: MeetingDraft; now: number; onOpenRecord(record: RecordRef): void }) {
  const state = draft.state;
  if (state.state === "new") return null;
  return (
    <article className="mt-draft settled" aria-label={`Draft ${draft.id}`} data-draft={draft.id}>
      <div className="mt-draft__head">
        <DraftKindPill kind={draft.kind} /> <span className="mono dim mt-draft__id">{draft.id}</span>{" "}
        <span className="mt-draft__settled">
          {state.state === "confirmed" ? (
            <>
              Confirmed as{" "}
              <button type="button" className="dl-textlink mono" onClick={() => onOpenRecord(state.record)}>
                {state.record.id}
              </button>
            </>
          ) : (
            settledText(state)
          )}
        </span>{" "}
        <span className="dim mt-draft__when" title={exactLocal(state.at) ?? undefined}>
          {relativeAgo(state.at, now)}
        </span>
      </div>
    </article>
  );
}

function NewDraft({ meeting, draft, me }: { meeting: Meeting; draft: OpenDraft; me: string | null }) {
  const confirm = useDecisions((s) => s.confirmMeetingDraft);
  const discard = useDecisions((s) => s.discardMeetingDraft);
  const [mode, setMode] = useState<"view" | "edit" | "discard">("view");
  // The completion form, with what the backend said is missing; null while it is closed.
  const [completing, setCompleting] = useState<Problem[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const textId = useId();
  const { proposal, quote, saidBy } = draft.content;
  const kind = draft.kind;

  /**
   * Runs one action; a failure shows one line, and a lost race is said by the
   * page's notice. A Confirm the backend cannot file as it stands
   * (`completing`) opens the completion form with what is missing.
   */
  const run = async (action: () => Promise<unknown>, completing = false) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      const failed = toDecisionsError(e);
      if (completing && failed.code === "invalid_input") {
        // The proposal cannot be filed as it stands: the person completes it.
        setCompleting(failed.problems);
      } else if (failed.code !== "version_conflict") {
        setError(needsTheService(failed) ? MEETINGS_NEED_SERVICE : failed.message);
      }
      setBusy(false);
      return;
    }
    // A settled draft is shown in place of this one.
    setBusy(false);
  };

  const onConfirm = () => {
    // A decision always needs its options written out: the backend would refuse it as it stands.
    if (kind === "decision") {
      setCompleting([]);
      return;
    }
    void run(() => confirm(meeting.id, draft.id, meeting.version, null), true);
  };

  return (
    <article className="mt-draft" aria-labelledby={textId} data-draft={draft.id}>
      <div className="mt-draft__head">
        <DraftKindPill kind={kind} /> <span className="mono dim mt-draft__id">{draft.id}</span>
        {draft.edited && (
          <>
            {" "}
            <span className="dl-tag">Edited</span>
          </>
        )}
      </div>
      {mode === "edit" ? (
        <>
          <h3 className="sr-only" id={textId}>
            {proposal.text}
          </h3>
          <DraftEditForm meeting={meeting.id} version={meeting.version} draft={draft} onDone={() => setMode("view")} />
        </>
      ) : (
        <>
          <h3 className="mt-draft__text selectable" id={textId}>
            {proposal.text}
          </h3>
          {proposal.detail && <p className="mt-draft__detail selectable">{proposal.detail}</p>}
          <dl className="mt-draft__facts">
            <div>
              <dt>{WHO_LABEL[kind]}</dt>
              <dd className={proposal.who ? undefined : "mt-draft__unmatched"}>{whoText(proposal, me)}</dd>
            </div>
            {/* A question is filed with no date, so none is shown for one. */}
            {kind !== "question" && (proposal.due || kind === "expectation") && (
              <div>
                <dt>{DUE_LABEL[kind]}</dt>
                <dd className={proposal.due ? undefined : "mt-draft__unmatched"}>{proposal.due ? dayText(proposal.due) : "No date given"}</dd>
              </div>
            )}
            {proposal.options.length > 0 && (
              <div>
                <dt>{OPTIONS_LABEL[kind]}</dt>
                <dd>{proposal.options.join(" · ")}</dd>
              </div>
            )}
            {proposal.project && (
              <div>
                <dt>Project</dt>
                <dd>{proposal.project}</dd>
              </div>
            )}
          </dl>
          <figure className="mt-draft__quote">
            <blockquote className="selectable">{quote}</blockquote>
            {saidBy && <figcaption className="dim">Said by {saidBy}</figcaption>}
          </figure>
          <p className="mt-draft__as dim">{filedAsText(kind, proposal.who, me)}</p>
          {mode === "discard" ? (
            <div className="mt-draft__actions" role="group" aria-label="Discard this draft?">
              <span className="mt-draft__ask">Discard this draft? What it says is erased for good.</span>
              <button type="button" className="btn danger" disabled={busy} onClick={() => void run(() => discard(meeting.id, draft.id, meeting.version))}>
                {busy ? "Discarding…" : "Discard it"}
              </button>
              <button type="button" className="btn" disabled={busy} onClick={() => setMode("view")}>
                Keep it
              </button>
            </div>
          ) : (
            <div className="mt-draft__actions">
              <button type="button" className="btn primary" disabled={busy} onClick={onConfirm}>
                {busy ? "Confirming…" : confirmLabel(kind)}
              </button>
              <button type="button" className="btn" disabled={busy} onClick={() => setMode("edit")}>
                Edit
              </button>
              <button type="button" className="btn" disabled={busy} onClick={() => setMode("discard")}>
                Discard
              </button>
            </div>
          )}
          {error && (
            <p className="dialog-error mt-draft__error" role="alert">
              {error}
            </p>
          )}
        </>
      )}
      {completing && (
        <CompleteDraftDialog
          meeting={meeting.id}
          meetingTitle={meeting.title}
          version={meeting.version}
          draft={draft}
          problems={completing}
          onClose={() => setCompleting(null)}
        />
      )}
    </article>
  );
}
