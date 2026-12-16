// Settings for Decisions: the team's service (its address, how reaching it
// goes, signing in with a device token), the desktop app's "This computer
// carries out decisions" switch with its limits, the people who may sign in
// (admins only) and the viewer's devices.

import { useEffect, useId, useState, type FormEvent, type ReactNode } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useIsPhone } from "../../lib/layout";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useNow } from "../../lib/useNow";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { Device, Person, RunnerSettings } from "../types";
import { CONNECTION_LABEL, sameLogin } from "../lib/text";
import "./SettingsDialog.css";

const message = (e: unknown) => toDecisionsError(e).message;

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
        {connected && admin && <PeopleSection />}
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

function RunnerSection() {
  const runner = useDecisions((s) => s.runner);
  const setRunner = useDecisions((s) => s.setRunner);
  const loadRunner = useDecisions((s) => s.loadRunner);
  const [cap, setCap] = useState(String(runner?.maxStartsPerDay ?? 5));
  const [error, setError] = useState<string | null>(null);
  const switchId = useId();
  const explainId = useId();
  const capId = useId();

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
  const current: RunnerSettings = runner ?? { enabled: false, maxStartsPerDay: 5, gradeNewDecisions: true };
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
        prepared threads, answer question cards, and start gradings. Each action is shown to you before it runs and written to the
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
          <span>Grade new decisions on this computer</span>
        </label>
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
      {people == null ? (
        <p className="dim dl-settings__text">Loading…</p>
      ) : (
        <ul className="dl-settings__list">
          {people.map((p) => (
            <li key={p.login}>
              <span className="dl-settings__name">{p.login}</span>
              <span className="dim">{p.admin ? "Admin" : p.addedBy ? `Added by ${p.addedBy}` : ""}</span>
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
