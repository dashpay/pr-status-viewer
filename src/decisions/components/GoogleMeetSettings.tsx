// "Google Meet" in the Decisions settings (desktop app only): how reading it
// goes, in words; signing in with Google and out again; whether Gemini notes
// can be read; "Read every meeting I organize"; and the chosen meeting series,
// added by code or by a Meet link. Where there is no Google client (the
// team's service hands none out, and the app's config names none), only the
// one sentence that says why, and "Sign out of Google" while a sign-in is
// still kept.

import { useEffect, useId, useState, type FormEvent } from "react";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { GoogleReadingSettings } from "../types";
import { GOOGLE_STATE_LABEL, meetingCodeFrom } from "../lib/meetingText";
import { exactLocal } from "../../lib/format";
import "./SettingsDialog.css";
import "./GoogleMeetSettings.css";

/** What is read, and when nothing is. */
export const GOOGLE_EXPLAINED =
  "Google lists only the meetings you organize, so only those can be read: their transcripts, and their Gemini notes when you allow it. Nothing is read while “Draft from meetings on this computer” is off.";

export function GoogleMeetSection() {
  const google = useDecisions((s) => s.google);
  const load = useDecisions((s) => s.loadGoogle);
  const runner = useDecisions((s) => s.runner);
  const signIn = useDecisions((s) => s.googleSignIn);
  const signOut = useDecisions((s) => s.googleSignOut);
  const setReading = useDecisions((s) => s.setGoogleReading);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [series, setSeries] = useState("");
  const [seriesProblem, setSeriesProblem] = useState<string | null>(null);
  const titleId = useId();
  const explainId = useId();
  const switchId = useId();
  const seriesId = useId();

  // Read again each time Settings opens: the sign-in can end at Google,
  // and "Last read" moves, while the dialog is closed.
  useEffect(() => {
    void load();
  }, [load]);

  const act = async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(toDecisionsError(e).message);
    } finally {
      setBusy(false);
    }
  };
  const save = (next: GoogleReadingSettings) => act(() => setReading(next));

  const addSeries = (event: FormEvent) => {
    event.preventDefault();
    if (!google) return;
    const code = meetingCodeFrom(series);
    if (!code) {
      setSeriesProblem("Paste a Google Meet link, or a meeting code such as abc-mnop-xyz.");
      return;
    }
    setSeriesProblem(null);
    setSeries("");
    if (google.reading.series.includes(code)) return;
    void save({ ...google.reading, series: [...google.reading.series, code] });
  };

  const draftingOff = !runner?.enabled || !runner.draftMeetings;

  let body;
  if (!google) {
    body = (
      <p className="dl-settings__text dim" role="status">
        Reading how Google Meet is set up…
      </p>
    );
  } else if (google.state === "notAvailable") {
    body = (
      <>
        <p className="dl-settings__text">{google.message ?? "Google Meet is not set up for the team yet."}</p>
        {google.signInKept && (
          <>
            <p className="dl-settings__text">A Google sign-in is still kept on this computer. Nothing is read with it now.</p>
            <button type="button" className="btn dl-settings__signout" disabled={busy} onClick={() => void act(signOut)}>
              Sign out of Google
            </button>
          </>
        )}
      </>
    );
  } else {
    const signedIn = google.state === "signedIn";
    body = (
      <>
        <p className="dl-settings__status">
          <span className={`dl-settings__state mt-google__state ${google.state}`}>{GOOGLE_STATE_LABEL[google.state]}</span>
          {signedIn && google.email && <span> as {google.email}</span>}
        </p>
        {google.state === "unavailable" && google.message && <p className="dl-settings__text">{google.message}</p>}
        <p className="dl-settings__text dim" id={explainId}>
          {GOOGLE_EXPLAINED}
        </p>
        {draftingOff && <p className="dl-settings__text mt-google__off">“Draft from meetings on this computer” is off, so nothing is read now.</p>}
        {signedIn ? (
          <>
            <p className="dl-settings__text">
              {google.notes ? "Gemini notes: can be read" : "Gemini notes: not allowed; only transcripts are read"}
            </p>
            {google.lastReadAt && <p className="dl-settings__text dim">Last read {exactLocal(google.lastReadAt) ?? google.lastReadAt}</p>}
            <label className="dl-settings__switch" htmlFor={switchId}>
              <input
                id={switchId}
                type="checkbox"
                role="switch"
                checked={google.reading.organized}
                aria-describedby={explainId}
                disabled={busy}
                onChange={(e) => void save({ ...google.reading, organized: e.target.checked })}
              />
              <span className="dl-settings__switch-label">Read every meeting I organize</span>
              <span className="dl-settings__switch-state">{google.reading.organized ? "On" : "Off"}</span>
            </label>
            <div className="mt-google__series">
              <span className="dialog-label">Meeting series to read</span>
              {google.reading.series.length === 0 ? (
                <p className="dl-settings__text dim">None chosen.</p>
              ) : (
                <ul className="dl-settings__list">
                  {google.reading.series.map((code) => (
                    <li key={code}>
                      <span className="mono dl-settings__name">{code}</span>
                      <span />
                      <button
                        type="button"
                        className="btn ghost"
                        aria-label={`Remove ${code}`}
                        disabled={busy}
                        onClick={() => void save({ ...google.reading, series: google.reading.series.filter((c) => c !== code) })}
                      >
                        Remove
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              <form className="mt-google__add" onSubmit={addSeries} noValidate>
                <label className="sr-only" htmlFor={seriesId}>
                  Add a meeting series: a Meet link or code
                </label>
                <input
                  id={seriesId}
                  className="input"
                  placeholder="https://meet.google.com/abc-mnop-xyz"
                  autoComplete="off"
                  spellCheck={false}
                  value={series}
                  aria-invalid={seriesProblem ? true : undefined}
                  aria-describedby={seriesProblem ? `${seriesId}-problem` : undefined}
                  onChange={(e) => setSeries(e.target.value)}
                />
                <button type="submit" className="btn" disabled={busy || !series.trim()}>
                  Add
                </button>
              </form>
              {seriesProblem && (
                <span className="dialog-error" id={`${seriesId}-problem`}>
                  {seriesProblem}
                </span>
              )}
            </div>
            <button type="button" className="btn dl-settings__signout" disabled={busy} onClick={() => void act(signOut)}>
              Sign out of Google
            </button>
          </>
        ) : (
          <button type="button" className="btn primary mt-google__signin" disabled={busy} onClick={() => void act(signIn)}>
            {busy ? "Waiting for Google…" : "Sign in with Google"}
          </button>
        )}
      </>
    );
  }

  return (
    <section className="dl-settings__section" aria-labelledby={titleId}>
      <h3 className="dl-settings__title" id={titleId}>
        Google Meet
      </h3>
      {body}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
