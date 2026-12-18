// The viewer's own Slack nudges, in Decisions settings: on or off, their
// Slack member ID, their time zone and quiet hours, why Slack could not
// reach them, and the last few nudges the team's service set out to send.
// The service sends them; this only reads and changes the viewer's own
// settings, at the version read. Loaded on its own, apart from the dialog.

import { useEffect, useId, useState, type FormEvent } from "react";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useNow } from "../../lib/useNow";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { NudgeSettings as Settings, NudgeSettingsView } from "../types";
import {
  MEMBER_ID_HINT,
  NUDGES_EXPLAINED,
  NUDGES_NOT_DELIVERED,
  NUDGE_KIND_LABEL,
  NUDGE_STATE_LABEL,
  hourText,
  localTimeZone,
  nudgeAboutText,
  slackMemberProblem,
} from "../lib/nudgeText";
import "./NudgeSettings.css";

const message = (e: unknown) => toDecisionsError(e).message;

/** The form of the viewer's nudge settings, as typed. */
interface NudgeDraft {
  on: boolean;
  slackUser: string;
  timeZone: string;
  from: number;
  to: number;
  weekends: boolean;
}

const HOURS = Array.from({ length: 24 }, (_, hour) => hour);

/** The form for `settings`. Someone who never set any starts in this computer's time zone. */
function draftOf(settings: Settings): NudgeDraft {
  const zone = settings.version === 0 && settings.timeZone === "UTC" ? (localTimeZone() ?? "UTC") : settings.timeZone;
  return {
    on: settings.on,
    slackUser: settings.slackUser ?? "",
    timeZone: zone,
    from: settings.quiet.from,
    to: settings.quiet.to,
    weekends: settings.quiet.weekends,
  };
}

/** The time zones the browser knows, for the field's suggestions. Empty when it does not say. */
function knownTimeZones(): string[] {
  try {
    const intl = Intl as unknown as { supportedValuesOf?: (key: string) => string[] };
    return intl.supportedValuesOf?.("timeZone") ?? [];
  } catch {
    return [];
  }
}

/** The viewer's own Slack nudges: where they go, when they may come, and the last few sent. Inside the "Slack nudges" section. */
export function NudgeSettings() {
  const read = useDecisions((s) => s.nudgeSettings);
  const put = useDecisions((s) => s.putNudgeSettings);
  const now = useNow();
  const [view, setView] = useState<NudgeSettingsView | null>(null);
  const [draft, setDraft] = useState<NudgeDraft | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [zones] = useState(knownTimeZones);
  const switchId = useId();
  const explainId = useId();
  const memberId = useId();
  const memberHint = useId();
  const zoneId = useId();
  const zoneHint = useId();
  const zoneList = useId();
  const quietId = useId();
  const quietHint = useId();
  const local = localTimeZone();

  const show = (next: NudgeSettingsView) => {
    setView(next);
    setDraft(draftOf(next.settings));
  };
  useEffect(() => {
    read()
      .then(show)
      .catch((e: unknown) => setError(message(e)));
  }, [read]);

  if (!view || !draft) {
    return error ? (
      <p className="dialog-error" role="alert">
        {error}
      </p>
    ) : (
      <p className="dim dl-settings__text">Loading…</p>
    );
  }

  const settings = view.settings;
  const edit = (change: Partial<NudgeDraft>) => {
    setDraft({ ...draft, ...change });
    setSaved(false);
  };
  const member = draft.slackUser.trim();
  const memberProblem = slackMemberProblem(member);
  const needsMember = draft.on && !member;
  const changed =
    draft.on !== settings.on ||
    member !== (settings.slackUser ?? "") ||
    draft.timeZone.trim() !== settings.timeZone ||
    draft.from !== settings.quiet.from ||
    draft.to !== settings.quiet.to ||
    draft.weekends !== settings.quiet.weekends;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!changed || memberProblem || needsMember) return;
    setBusy(true);
    setError(null);
    setSaved(false);
    try {
      show(
        await put({
          expectedVersion: settings.version,
          slackUser: member || null,
          on: draft.on,
          timeZone: draft.timeZone.trim(),
          quiet: { from: draft.from, to: draft.to, weekends: draft.weekends },
        }),
      );
      setSaved(true);
    } catch (err) {
      const refusal = toDecisionsError(err);
      if (refusal.code === "version_conflict") {
        // Changed on another device: show them as they are now.
        try {
          show(await read());
        } catch {
          // The sentence below says enough.
        }
        setError("Your nudge settings were changed elsewhere. They are shown as they are now; make your change again.");
      } else {
        setError(refusal.message);
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {!view.delivery && <p className="dl-settings__text dim">{NUDGES_NOT_DELIVERED}</p>}
      {settings.problem && (
        <p className="dl-settings__text dl-nudges__problem" role="status">
          <strong>Not delivered.</strong> {settings.problem}
        </p>
      )}
      <form className="dl-nudges" onSubmit={(e) => void save(e)}>
        <label className="dl-settings__switch" htmlFor={switchId}>
          <input
            id={switchId}
            type="checkbox"
            role="switch"
            checked={draft.on}
            aria-describedby={explainId}
            onChange={(e) => edit({ on: e.target.checked })}
          />
          <span className="dl-settings__switch-label">Send me Slack nudges</span>
          <span className="dl-settings__switch-state">{draft.on ? "On" : "Off"}</span>
        </label>
        <p className="dl-settings__text dim" id={explainId}>
          {NUDGES_EXPLAINED}
        </p>
        <div className="dl-settings__row dl-nudges__row">
          <label className="dialog-label" htmlFor={memberId}>
            Slack member ID
          </label>
          <input
            id={memberId}
            className="input mono"
            placeholder="U012AB3CD"
            autoComplete="off"
            spellCheck={false}
            aria-describedby={memberHint}
            aria-invalid={memberProblem != null || needsMember}
            value={draft.slackUser}
            onChange={(e) => edit({ slackUser: e.target.value })}
          />
          <span className={`dl-field__hint dl-settings__hint ${memberProblem || needsMember ? "dl-nudges__wrong" : "dim"}`} id={memberHint}>
            {memberProblem ?? (needsMember ? "Give your Slack member ID to get nudges in Slack." : MEMBER_ID_HINT)}
          </span>
        </div>
        <div className="dl-settings__row dl-nudges__row">
          <label className="dialog-label" htmlFor={zoneId}>
            Time zone
          </label>
          <input
            id={zoneId}
            className="input"
            list={zones.length ? zoneList : undefined}
            autoComplete="off"
            spellCheck={false}
            aria-describedby={zoneHint}
            value={draft.timeZone}
            onChange={(e) => edit({ timeZone: e.target.value })}
          />
          {zones.length > 0 && (
            <datalist id={zoneList}>
              {zones.map((zone) => (
                <option key={zone} value={zone} />
              ))}
            </datalist>
          )}
          <span className="dl-field__hint dim dl-settings__hint" id={zoneHint}>
            Quiet hours are in this time zone, such as Europe/Berlin.
            {local && local !== draft.timeZone.trim() && ` This computer is in ${local}.`}
          </span>
        </div>
        <div className="dl-settings__row dl-nudges__row">
          <span className="dialog-label" id={quietId}>
            Quiet hours
          </span>
          <div className="dl-nudges__quiet" role="group" aria-labelledby={quietId} aria-describedby={quietHint}>
            <label className="dl-nudges__hour">
              <span>From</span>
              <select className="input" value={draft.from} onChange={(e) => edit({ from: Number(e.target.value) })}>
                {HOURS.map((hour) => (
                  <option key={hour} value={hour}>
                    {hourText(hour)}
                  </option>
                ))}
              </select>
            </label>
            <label className="dl-nudges__hour">
              <span>to</span>
              <select className="input" value={draft.to} onChange={(e) => edit({ to: Number(e.target.value) })}>
                {HOURS.map((hour) => (
                  <option key={hour} value={hour}>
                    {hourText(hour)}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <span className="dl-field__hint dim dl-settings__hint" id={quietHint}>
            {draft.from === draft.to
              ? "No quiet hours at night."
              : `Nothing is sent from ${hourText(draft.from)} to ${hourText(draft.to)}. What falls due then waits until they are over.`}
          </span>
        </div>
        <label className="dl-check">
          <input type="checkbox" checked={draft.weekends} onChange={(e) => edit({ weekends: e.target.checked })} />
          <span>Quiet at weekends</span>
        </label>
        <div className="dl-nudges__save">
          <button type="submit" className="btn primary" disabled={busy || !changed || memberProblem != null || needsMember}>
            Save
          </button>
          {saved && !changed && (
            <span className="dim" role="status">
              Saved.
            </span>
          )}
        </div>
      </form>
      {view.recent.length > 0 && (
        <>
          <h4 className="dl-nudges__subtitle">Lately</h4>
          <ul className="dl-settings__list dl-nudges__recent">
            {view.recent.map((record) => (
              <li key={record.key}>
                <span className="dl-settings__name">
                  {NUDGE_KIND_LABEL[record.kind]} <span className="dim mono">{nudgeAboutText(record)}</span>
                </span>
                <span className="dim" title={exactLocal(record.claimedAt) ?? undefined}>
                  {relativeAgo(record.claimedAt, now)}
                </span>
                <span className={`dl-nudges__state ${record.state}`}>{NUDGE_STATE_LABEL[record.state]}</span>
              </li>
            ))}
          </ul>
        </>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}
