// Settings for Decisions: the team's service (its address, how reaching it
// goes, signing in with a device token), the desktop app's "This computer
// carries out decisions" switch with its limits and what it may do (grade,
// group the roadmap, draft from meetings), Google Meet, the people who may
// sign in (admins only), the teams an expectation can be of (an admin adds,
// edits and removes them), the viewer's own Slack nudges and the viewer's
// devices.

import { Suspense, lazy, useEffect, useId, useState, type FormEvent, type ReactNode } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useIsPhone } from "../../lib/layout";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useNow } from "../../lib/useNow";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { Device, DeviceKind, Person, Problem, RunnerSettings, Team } from "../types";
import { CONNECTION_LABEL, sameLogin } from "../lib/text";
import { GoogleMeetSection } from "./GoogleMeetSettings";
import "./OptionFields.css";
import "./SettingsDialog.css";

const message = (e: unknown) => toDecisionsError(e).message;

// Its own chunk: the web page is built as one, and stays under 500 kB.
const NudgeSettings = lazy(() => import("./NudgeSettings").then((m) => ({ default: m.NudgeSettings })));

export function SettingsDialog({ onClose }: { onClose(): void }) {
  const features = useDecisions((s) => s.features);
  const connected = useDecisions((s) => s.connection?.state === "connected");
  const admin = useDecisions((s) => s.me?.admin ?? false);
  const isPhone = useIsPhone();
  return (
    <Dialog title="Decisions settings" onClose={onClose} size="lg">
      <div className="dialog-body dl-settings">
        <ServiceSection />
        {features.runner && !isPhone && <RunnerSection />}
        {features.bringInMeeting && !isPhone && <GoogleMeetSection />}
        {connected && admin && <PeopleSection />}
        {connected && features.expectations && <TeamsSection admin={admin} />}
        {connected && (
          <Section title="Slack nudges">
            <Suspense fallback={<p className="dim dl-settings__text">Loading…</p>}>
              <NudgeSettings />
            </Suspense>
          </Section>
        )}
        {connected && <DevicesSection />}
      </div>
      <div className="dialog-actions">
        <button type="button" className="btn primary" onClick={onClose}>
          Done
        </button>
      </div>
    </Dialog>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section className="dl-settings__section" aria-labelledby={id}>
      <h3 className="dl-settings__title" id={id}>
        {title}
      </h3>
      {children}
    </section>
  );
}

function ServiceSection() {
  const connection = useDecisions((s) => s.connection);
  const features = useDecisions((s) => s.features);
  const me = useDecisions((s) => s.me);
  const signInUrl = useDecisions((s) => s.signInUrl);
  const setAddress = useDecisions((s) => s.setAddress);
  const signIn = useDecisions((s) => s.signIn);
  const signOut = useDecisions((s) => s.signOut);
  const [address, setAddressText] = useState(connection?.address ?? "");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const addressId = useId();
  const tokenId = useId();
  const tokenHint = useId();
  const state = connection?.state ?? "notSetUp";

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };

  const saveAddress = (e: FormEvent) => {
    e.preventDefault();
    void run(() => setAddress(address.trim() || null));
  };
  const sendToken = (e: FormEvent) => {
    e.preventDefault();
    // The token goes to the backend, which keeps it in the keychain; the form forgets it at once.
    const value = token.trim();
    setToken("");
    if (value) void run(() => signIn(value));
  };

  return (
    <Section title="The team's decisions service">
      <p className="dl-settings__status">
        <span className={`dl-settings__state ${state}`}>{CONNECTION_LABEL[state]}</span>
        {state === "connected" && (connection?.login ?? me?.login) && <span> as {connection?.login ?? me?.login}</span>}
        {connection?.address && <span className="dim mono dl-settings__address"> {connection.address}</span>}
      </p>
      {connection?.message && state !== "connected" && <p className="dl-settings__text">{connection.message}</p>}
      {!features.connectionSettings ? (
        state !== "connected" &&
        signInUrl && (
          <a className="btn primary dl-settings__link" href={signInUrl}>
            Sign in with GitHub
          </a>
        )
      ) : (
        <>
          <form className="dl-settings__row" onSubmit={saveAddress}>
            <label className="dialog-label" htmlFor={addressId}>
              Address
            </label>
            <input
              id={addressId}
              className="input"
              placeholder="https://decisions.example.org"
              autoComplete="off"
              spellCheck={false}
              value={address}
              onChange={(e) => setAddressText(e.target.value)}
            />
            <button type="submit" className="btn" disabled={busy || address.trim() === (connection?.address ?? "")}>
              Save
            </button>
          </form>
          {connection?.address && state !== "connected" && (
            <form className="dl-settings__row" onSubmit={sendToken}>
              <label className="dialog-label" htmlFor={tokenId}>
                Device token
              </label>
              <input
                id={tokenId}
                className="input mono"
                type="password"
                autoComplete="off"
                spellCheck={false}
                aria-describedby={tokenHint}
                value={token}
                onChange={(e) => setToken(e.target.value)}
              />
              <button type="submit" className="btn primary" disabled={busy || !token.trim()}>
                Sign in
              </button>
              <span className="dl-field__hint dim dl-settings__hint" id={tokenHint}>
                Make one under Devices on the service's page and paste it here once. It is kept in the system keychain, never in the app's files.
              </span>
            </form>
          )}
          {state === "connected" && (
            <button type="button" className="btn dl-settings__signout" disabled={busy} onClick={() => void run(signOut)}>
              Sign out of the service
            </button>
          )}
        </>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </Section>
  );
}

/** The one sentence under "Draft from meetings on this computer". */
export const DRAFT_MEETINGS_EXPLAINED =
  "Meetings you bring in, or that are read from Google Meet, are drafted here by an agent thread each, counted against the cap above. Their text stays on this computer and is deleted once drafted.";

/** The one sentence under "Answer “What's left?” on this computer". */
export const ANSWER_WHATS_LEFT_EXPLAINED =
  "When you ask “What's left?” of an epic or a category, from here, your phone or the web page, this computer starts an agent thread that reads the code and GitHub and answers. Each answer costs a model run, counted against the cap above.";

/** The one sentence under "Run QA on this computer". */
export const RUN_QA_EXPLAINED =
  "When you ask for QA from here, your phone or the web page, this computer brings up a local network and runs the tests on it with Opus 5.6, one run at a time and only with 150 GB free; each run can take hours, costs model time and counts against the cap above.";

/** The one sentence under "Group the roadmap on this computer". */
export const GROUP_ROADMAP_EXPLAINED =
  "By itself it starts at most one agent thread every 20 hours for the whole team, which puts issues, pull requests and decisions into epics, and each run costs money.";

function RunnerSection() {
  const runner = useDecisions((s) => s.runner);
  const setRunner = useDecisions((s) => s.setRunner);
  const loadRunner = useDecisions((s) => s.loadRunner);
  const [cap, setCap] = useState(String(runner?.maxStartsPerDay ?? 5));
  const [error, setError] = useState<string | null>(null);
  const switchId = useId();
  const explainId = useId();
  const capId = useId();
  const groupingId = useId();
  const meetingsId = useId();
  const whatsLeftId = useId();
  const qaId = useId();

  useEffect(() => {
    if (!runner) void loadRunner();
  }, [runner, loadRunner]);
  useEffect(() => {
    if (runner) setCap(String(runner.maxStartsPerDay));
  }, [runner?.maxStartsPerDay]);

  const save = async (next: RunnerSettings) => {
    setError(null);
    try {
      await setRunner(next);
    } catch (e) {
      setError(message(e));
    }
  };
  const current: RunnerSettings = runner ?? { enabled: false, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false };
  const saveCap = () => {
    const n = Number(cap);
    if (Number.isInteger(n) && n !== current.maxStartsPerDay) void save({ ...current, maxStartsPerDay: n });
  };

  return (
    <Section title="This computer">
      <label className="dl-settings__switch" htmlFor={switchId}>
        <input
          id={switchId}
          type="checkbox"
          role="switch"
          checked={current.enabled}
          aria-describedby={explainId}
          disabled={!runner}
          onChange={(e) => void save({ ...current, enabled: e.target.checked })}
        />
        <span className="dl-settings__switch-label">This computer carries out decisions</span>
        <span className="dl-settings__switch-state">{current.enabled ? "On" : "Off"}</span>
      </label>
      <p className="dl-settings__text dim" id={explainId}>
        When it is on, PR Status on this computer may act in T3 Code for your answered decisions: message the threads that wait, start
        prepared threads, answer question cards, and start gradings. It may also start a thread you ask for, such as one you task
        with an expectation. Each action is shown to you before it runs and written to the
        decision's history. Off, it only reads.
      </p>
      <fieldset className="dl-settings__sub" disabled={!current.enabled}>
        <div className="dl-settings__row">
          <label className="dialog-label" htmlFor={capId}>
            New threads a day, at most
          </label>
          <input
            id={capId}
            className="input dl-settings__number"
            type="number"
            min={1}
            max={50}
            value={cap}
            onChange={(e) => setCap(e.target.value)}
            onBlur={saveCap}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                saveCap();
              }
            }}
          />
        </div>
        <label className="dl-check">
          <input type="checkbox" checked={current.gradeNewDecisions} onChange={(e) => void save({ ...current, gradeNewDecisions: e.target.checked })} />
          <span>Run the gradings asked for on this computer</span>
        </label>
        <label className="dl-check">
          <input
            type="checkbox"
            checked={current.groupRoadmap}
            aria-describedby={groupingId}
            onChange={(e) => void save({ ...current, groupRoadmap: e.target.checked })}
          />
          <span>Group the roadmap on this computer</span>
        </label>
        <p className="dl-settings__text dl-settings__note dim" id={groupingId}>
          {GROUP_ROADMAP_EXPLAINED}
        </p>
        <label className="dl-check">
          <input
            type="checkbox"
            checked={current.draftMeetings}
            aria-describedby={meetingsId}
            onChange={(e) => void save({ ...current, draftMeetings: e.target.checked })}
          />
          <span>Draft from meetings on this computer</span>
        </label>
        <p className="dl-settings__text dl-settings__note dim" id={meetingsId}>
          {DRAFT_MEETINGS_EXPLAINED}
        </p>
        <label className="dl-check">
          <input
            type="checkbox"
            checked={current.answerWhatsLeft}
            aria-describedby={whatsLeftId}
            onChange={(e) => void save({ ...current, answerWhatsLeft: e.target.checked })}
          />
          <span>Answer “What's left?” on this computer</span>
        </label>
        <p className="dl-settings__text dl-settings__note dim" id={whatsLeftId}>
          {ANSWER_WHATS_LEFT_EXPLAINED}
        </p>
        <label className="dl-check">
          <input
            type="checkbox"
            checked={current.runQa}
            aria-describedby={qaId}
            onChange={(e) => void save({ ...current, runQa: e.target.checked })}
          />
          <span>Run QA on this computer</span>
        </label>
        <p className="dl-settings__text dl-settings__note dim" id={qaId}>
          {RUN_QA_EXPLAINED}
        </p>
      </fieldset>
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </Section>
  );
}

function PeopleSection() {
  const listPeople = useDecisions((s) => s.people);
  const addPerson = useDecisions((s) => s.addPerson);
  const setDcg = useDecisions((s) => s.setDcg);
  const setRole = useDecisions((s) => s.setRole);
  const removePerson = useDecisions((s) => s.removePerson);
  const me = useDecisions((s) => s.me?.login ?? null);
  const [people, setPeople] = useState<Person[] | null>(null);
  const [login, setLogin] = useState("");
  const [error, setError] = useState<string | null>(null);
  const addId = useId();

  useEffect(() => {
    listPeople()
      .then(setPeople)
      .catch((e: unknown) => setError(message(e)));
  }, [listPeople]);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    try {
      const person = await addPerson(login);
      setPeople((p) => [...(p ?? []), person]);
      setLogin("");
    } catch (err) {
      setError(message(err));
    }
  };
  const mark = async (who: string, says: () => Promise<Person>) => {
    setError(null);
    try {
      const person = await says();
      setPeople((p) => (p ?? []).map((x) => (x.login === who ? person : x)));
    } catch (err) {
      setError(message(err));
    }
  };
  const remove = async (who: string) => {
    setError(null);
    try {
      await removePerson(who);
      setPeople((p) => (p ?? []).filter((x) => x.login !== who));
    } catch (err) {
      setError(message(err));
    }
  };

  return (
    <Section title="People who may sign in">
      <p className="dim dl-settings__text">
        A DCG team member reads every restricted decision (S-). Anyone else reads only those they decide, filed or are
        involved in. When people who decide together disagree, those marked "Overrides" may agree to an override: one of them is enough, or three
        against the choice of the CTO.
      </p>
      {people == null ? (
        <p className="dim dl-settings__text">Loading…</p>
      ) : (
        <ul className="dl-settings__list dl-settings__people">
          {people.map((p) => (
            <li key={p.login}>
              <span className="dl-settings__name">{p.login}</span>
              <span className="dim">{p.admin ? "Admin" : p.addedBy ? `Added by ${p.addedBy}` : ""}</span>
              <label className="dl-check">
                <input type="checkbox" checked={p.dcg ?? false} onChange={(e) => void mark(p.login, () => setDcg(p.login, e.target.checked))} aria-label={`${p.login} is a DCG team member`} />
                <span>DCG team</span>
              </label>
              <label className="dl-check">
                <input
                  type="checkbox"
                  checked={p.overrides ?? false}
                  onChange={(e) => void mark(p.login, () => setRole(p.login, { overrides: e.target.checked }))}
                  aria-label={`${p.login} may agree to an override`}
                />
                <span>Overrides</span>
              </label>
              <label className="dl-check">
                <input
                  type="checkbox"
                  checked={p.cto ?? false}
                  onChange={(e) => void mark(p.login, () => setRole(p.login, { cto: e.target.checked }))}
                  aria-label={`${p.login} is the CTO`}
                />
                <span>CTO</span>
              </label>
              {!sameLogin(p.login, me) && (
                <button type="button" className="btn ghost danger" onClick={() => void remove(p.login)} aria-label={`Remove ${p.login}`}>
                  Remove
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      <form className="dl-settings__row" onSubmit={(e) => void add(e)}>
        <label className="dialog-label" htmlFor={addId}>
          Add a GitHub login
        </label>
        <input id={addId} className="input" autoComplete="off" spellCheck={false} value={login} onChange={(e) => setLogin(e.target.value)} />
        <button type="submit" className="btn" disabled={!login.trim()}>
          Add
        </button>
      </form>
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </Section>
  );
}

/** Core's `TeamName`: 1 to 39 lower-case letters, digits or hyphens, not starting or ending with a hyphen. */
const TEAM_NAME = /^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$/;
/** A GitHub login, as core's `Login` reads it. */
const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$/;

interface TeamDraft {
  /** The team being edited, or null for a new one. */
  editing: string | null;
  name: string;
  title: string;
  lead: string;
  /** Logins separated by commas or spaces. */
  members: string;
}

const NEW_TEAM: TeamDraft = { editing: null, name: "", title: "", lead: "", members: "" };

const logins = (text: string) =>
  text
    .split(/[\s,]+/)
    .map((l) => l.trim().replace(/^@/, ""))
    .filter(Boolean);

function TeamsSection({ admin }: { admin: boolean }) {
  const listTeams = useDecisions((s) => s.teams);
  const putTeam = useDecisions((s) => s.putTeam);
  const removeTeam = useDecisions((s) => s.removeTeam);
  const [teams, setTeams] = useState<Team[] | null>(null);
  const [draft, setDraft] = useState<TeamDraft | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const base = useId();

  useEffect(() => {
    listTeams()
      .then(setTeams)
      .catch((e: unknown) => {
        setTeams([]);
        setError(message(e));
      });
  }, [listTeams]);

  const open = (next: TeamDraft | null) => {
    setDraft(next);
    setError(null);
    setProblems([]);
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!draft || busy) return;
    const name = draft.name.trim();
    const lead = draft.lead.trim().replace(/^@/, "");
    const members = logins(draft.members);
    // Only what a name or a login cannot be is said here; the rest is the service's to check.
    const local: Problem[] = [];
    if (!TEAM_NAME.test(name)) local.push({ field: "name", message: "Use 1 to 39 lower-case letters, digits or hyphens, such as mobile." });
    if (!LOGIN.test(lead)) local.push({ field: "lead", message: lead ? `"${lead}" is not a GitHub login.` : "Name who answers for the team." });
    const bad = members.find((m) => !LOGIN.test(m));
    if (bad) local.push({ field: "members", message: `"${bad}" is not a GitHub login.` });
    setError(null);
    setProblems(local);
    if (local.length) return;
    setBusy(true);
    try {
      const team = await putTeam(name, { title: draft.title.trim(), lead, members });
      setTeams((held) => {
        const rest = (held ?? []).filter((t) => t.name !== team.name);
        return [...rest, team].sort((a, b) => a.name.localeCompare(b.name));
      });
      setDraft(null);
    } catch (err) {
      const failed = toDecisionsError(err);
      setProblems(failed.problems);
      setError(failed.problems.length ? null : failed.message);
    } finally {
      setBusy(false);
    }
  };

  const remove = async (team: Team) => {
    setError(null);
    try {
      await removeTeam(team.name);
      setTeams((held) => (held ?? []).filter((t) => t.name !== team.name));
      if (draft?.editing === team.name) setDraft(null);
    } catch (err) {
      setError(message(err));
    }
  };

  const id = (name: string) => `${base}-${name}`;
  /** The problem of one field: `members[2]` is a member's. */
  const problemOf = (field: string) => problems.find((p) => p.field === field || p.field.startsWith(`${field}[`))?.message;
  const others = problems.filter((p) => !/^(name|title|lead|members)(\[\d+\])?$/.test(p.field));
  const field = (name: keyof Omit<TeamDraft, "editing">, label: string, extra: { placeholder?: string; disabled?: boolean; mono?: boolean } = {}) => (
    <div className="dl-field">
      <label className="dialog-label" htmlFor={id(name)}>
        {label}
      </label>
      <input
        id={id(name)}
        className={extra.mono ? "input mono" : "input"}
        autoComplete="off"
        spellCheck={false}
        placeholder={extra.placeholder}
        disabled={extra.disabled}
        value={draft?.[name] ?? ""}
        aria-invalid={problemOf(name) ? true : undefined}
        aria-describedby={problemOf(name) ? `${id(name)}-problem` : undefined}
        onChange={(e) => draft && setDraft({ ...draft, [name]: e.target.value })}
      />
      {problemOf(name) && (
        <span className="dialog-error" id={`${id(name)}-problem`}>
          {problemOf(name)}
        </span>
      )}
    </div>
  );

  return (
    <Section title="Teams">
      <p className="dl-settings__text dim">
        Something can be expected of a team. It goes to the team's lead, so it always waits on someone with a name.
      </p>
      {teams == null ? (
        <p className="dim dl-settings__text">Loading…</p>
      ) : teams.length === 0 ? (
        <p className="dim dl-settings__text">No teams yet.</p>
      ) : (
        <ul className="dl-settings__list dl-settings__teams">
          {teams.map((t) => (
            <li key={t.name}>
              <span className="dl-settings__name">
                {t.title} <span className="dim mono">{t.name}</span>
              </span>
              <span className="dim">
                Lead {t.lead}
                {t.members.length > 0 ? ` · Members ${t.members.join(", ")}` : " · No other members"}
              </span>
              {admin && (
                <span className="dl-settings__team-actions">
                  <button
                    type="button"
                    className="btn ghost"
                    aria-label={`Edit ${t.title}`}
                    onClick={() => open({ editing: t.name, name: t.name, title: t.title, lead: t.lead, members: t.members.join(", ") })}
                  >
                    Edit
                  </button>
                  <button type="button" className="btn ghost danger" aria-label={`Remove ${t.title}`} onClick={() => void remove(t)}>
                    Remove
                  </button>
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      {admin && !draft && (
        <button type="button" className="btn dl-settings__add" onClick={() => open(NEW_TEAM)}>
          Add a team
        </button>
      )}
      {admin && draft && (
        <form className="dl-settings__team" aria-label={draft.editing ? `Edit ${draft.editing}` : "New team"} onSubmit={(e) => void save(e)} noValidate>
          <div className="dl-field-row">
            {field("name", "Short name", { placeholder: "mobile", disabled: draft.editing != null, mono: true })}
            {field("title", "Title", { placeholder: "Mobile" })}
          </div>
          <div className="dl-field-row">
            {field("lead", "Lead", { placeholder: "Their GitHub login" })}
            {field("members", "Members", { placeholder: "Logins, separated by commas" })}
          </div>
          {others.map((p, i) => (
            <p key={i} className="dialog-error" role="alert">
              {p.message}
            </p>
          ))}
          <div className="dl-settings__token-actions">
            <button type="submit" className="btn primary" disabled={busy}>
              {busy ? "Saving…" : draft.editing ? "Save the team" : "Add the team"}
            </button>
            <button type="button" className="btn" onClick={() => open(null)}>
              Cancel
            </button>
          </div>
        </form>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </Section>
  );
}

/** What holds a token that is not a person's own device, in words; nothing for a person's. */
function deviceKindLabel(kind: DeviceKind): string | null {
  switch (kind) {
    case "person":
      return null;
    case "agent":
      return "agent's token, files and never answers";
    case "feed":
      return "feed token, reads the feed only";
  }
}

function DevicesSection() {
  const listDevices = useDecisions((s) => s.devices);
  const createDevice = useDecisions((s) => s.createDevice);
  const revokeDevice = useDecisions((s) => s.revokeDevice);
  const current = useDecisions((s) => s.me?.device?.id ?? null);
  const now = useNow();
  const [devices, setDevices] = useState<Device[] | null>(null);
  const [name, setName] = useState("");
  const [made, setMade] = useState<{ name: string; token: string } | null>(null);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const nameId = useId();
  const tokenId = useId();

  useEffect(() => {
    listDevices()
      .then(setDevices)
      .catch((e: unknown) => setError(message(e)));
  }, [listDevices]);

  const create = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    try {
      const result = await createDevice(name);
      setDevices((d) => [...(d ?? []), result.device]);
      setMade({ name: result.device.name, token: result.token });
      setCopied(false);
      setName("");
    } catch (err) {
      setError(message(err));
    }
  };
  const revoke = async (device: Device) => {
    setError(null);
    try {
      await revokeDevice(device.id);
      setDevices((d) => (d ?? []).map((x) => (x.id === device.id ? { ...x, revokedAt: new Date().toISOString() } : x)));
    } catch (err) {
      setError(message(err));
    }
  };
  const copy = async () => {
    if (!made) return;
    try {
      await navigator.clipboard.writeText(made.token);
      setCopied(true);
    } catch {
      setError("Could not copy the token. Select it and copy it by hand.");
    }
  };

  return (
    <Section title="Your devices">
      {devices == null ? (
        <p className="dim dl-settings__text">Loading…</p>
      ) : devices.length === 0 ? (
        <p className="dim dl-settings__text">No devices yet.</p>
      ) : (
        <ul className="dl-settings__list">
          {devices.map((d) => (
            <li key={d.id}>
              <span className="dl-settings__name">
                {d.name}
                {d.id === current && <span className="dim"> (this one)</span>}
                {deviceKindLabel(d.kind) && <span className="dim"> ({deviceKindLabel(d.kind)})</span>}
              </span>
              <span className="dim" title={d.lastSeenAt ? exactLocal(d.lastSeenAt) ?? undefined : undefined}>
                {d.revokedAt ? "Revoked" : d.lastSeenAt ? `Last seen ${relativeAgo(d.lastSeenAt, now)}` : "Not used yet"}
              </span>
              {!d.revokedAt && (
                <button type="button" className="btn ghost danger" onClick={() => void revoke(d)} aria-label={`Revoke ${d.name}`}>
                  Revoke
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {made ? (
        <div className="dl-settings__token" role="status">
          <label className="dialog-label" htmlFor={tokenId}>
            Token for {made.name}
          </label>
          <input id={tokenId} className="input mono selectable" readOnly value={made.token} onFocus={(e) => e.currentTarget.select()} />
          <p className="dl-settings__text">This is the only time it is shown. Paste it into Decisions settings on that device, then close this.</p>
          <div className="dl-settings__token-actions">
            <button type="button" className="btn" onClick={() => void copy()}>
              {copied ? "Copied" : "Copy"}
            </button>
            <button type="button" className="btn" onClick={() => setMade(null)}>
              I have saved it
            </button>
          </div>
        </div>
      ) : (
        <form className="dl-settings__row" onSubmit={(e) => void create(e)}>
          <label className="dialog-label" htmlFor={nameId}>
            Add a device
          </label>
          <input id={nameId} className="input" placeholder="Work laptop" value={name} onChange={(e) => setName(e.target.value)} />
          <button type="submit" className="btn" disabled={!name.trim()}>
            Make a token
          </button>
        </form>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </Section>
  );
}
