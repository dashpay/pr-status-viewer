// The decision page's smaller dialogs: defer, hand to a teammate, withdraw,
// "Not a decision", replace, change who can read it, add
// an option, add a link. Each says what it does, sends one call, and shows
// the backend's answer when it refuses.

import { useId, useState, type FormEvent, type ReactNode } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { toDecisionsError } from "../api";
import { CHANGED_NOTICE, useDecisions } from "../state/store";
import type { DecisionView, Direction, Problem, Visibility } from "../types";
import { LINK_KIND_HINT, LINK_KIND_LABEL, parseLinkInput, type LinkKind } from "../lib/linkInput";
import { DIRECTION_LABEL, isLocal, isRestricted, READERS_TEXT } from "../lib/text";
import { emptyOption, nextOptionId, OptionFields, optionFromDraft, type OptionDraft } from "./OptionFields";
import { MoveWarnings } from "./MoveWarnings";
import "./ActionDialogs.css";

export type PageDialog =
  | "defer"
  | "hand"
  | "involve"
  | "withdraw"
  | "notADecision"
  | "replace"
  | "changeType"
  | "addOption"
  | "addLink";

/** One call, with its busy state, the backend's sentence and its problems. */
function useRun(onDone: () => void) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    setProblems([]);
    try {
      await fn();
      onDone();
    } catch (e) {
      const err = toDecisionsError(e);
      setError(err.code === "version_conflict" ? CHANGED_NOTICE : err.message);
      setProblems(err.problems);
      setBusy(false);
    }
  };
  return { busy, error, problems, run };
}

function Frame({
  title,
  description,
  onClose,
  onSubmit,
  submit,
  busy,
  error,
  danger = false,
  disabled = false,
  size = "md",
  children,
}: {
  title: string;
  description?: ReactNode;
  onClose(): void;
  onSubmit(): void;
  submit: string;
  busy: boolean;
  error: string | null;
  danger?: boolean;
  disabled?: boolean;
  size?: "sm" | "md" | "lg";
  children?: ReactNode;
}) {
  const send = (e: FormEvent) => {
    e.preventDefault();
    if (!busy && !disabled) onSubmit();
  };
  return (
    <Dialog title={title} description={description} onClose={onClose} size={size}>
      <form className="dl-dialog-form" onSubmit={send}>
        <div className="dialog-body dl-dialog">
          {children}
          {error && (
            <p className="dialog-error" role="alert">
              {error}
            </p>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className={danger ? "btn danger" : "btn primary"} disabled={busy || disabled}>
            {busy ? "Working…" : submit}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

interface DialogProps {
  view: DecisionView;
  onClose(): void;
}

function todayPlus(days: number): string {
  const d = new Date();
  d.setDate(d.getDate() + days);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function DeferDialog({ view, onClose }: DialogProps) {
  const defer = useDecisions((s) => s.defer);
  const { busy, error, run } = useRun(onClose);
  const [kind, setKind] = useState<"date" | "event">("date");
  const [date, setDate] = useState(todayPlus(7));
  const [name, setName] = useState("");
  const id = useId();
  const d = view.decision;
  const ready = kind === "date" ? /^\d{4}-\d{2}-\d{2}$/.test(date) : name.trim() !== "";
  return (
    <Frame
      title="Defer"
      description="Put it aside. It comes back to you on the date, or when you bring it back after the event."
      onClose={onClose}
      onSubmit={() =>
        void run(() => {
          const [y, m, day] = date.split("-").map(Number);
          const until =
            kind === "date"
              ? { kind: "date" as const, at: new Date(y, m - 1, day, 9).toISOString() }
              : { kind: "event" as const, name: name.trim() };
          return defer(d.id, d.version, until);
        })
      }
      submit="Defer"
      busy={busy}
      error={error}
      disabled={!ready}
    >
      <div className="seg dl-dialog__seg" role="group" aria-label="Defer until">
        <button type="button" aria-pressed={kind === "date"} onClick={() => setKind("date")}>
          A date
        </button>
        <button type="button" aria-pressed={kind === "event"} onClick={() => setKind("event")}>
          An event
        </button>
      </div>
      {kind === "date" ? (
        <>
          <label className="dialog-label" htmlFor={id}>
            Until
          </label>
          <input id={id} className="input" type="date" min={todayPlus(1)} value={date} onChange={(e) => setDate(e.target.value)} />
        </>
      ) : (
        <>
          <label className="dialog-label" htmlFor={id}>
            Until this happens
          </label>
          <input id={id} className="input" placeholder="the 5.2 release" value={name} onChange={(e) => setName(e.target.value)} />
        </>
      )}
    </Frame>
  );
}

export function HandDialog({ view, onClose }: DialogProps) {
  const handTo = useDecisions((s) => s.handTo);
  const { busy, error, run } = useRun(onClose);
  const [login, setLogin] = useState("");
  const id = useId();
  const d = view.decision;
  return (
    <Frame
      title="Hand to a teammate"
      description="They become the decider. Only they can answer it after this."
      onClose={onClose}
      onSubmit={() => void run(() => handTo(d.id, d.version, login))}
      submit="Hand over"
      busy={busy}
      error={error}
      disabled={!login.trim()}
    >
      <label className="dialog-label" htmlFor={id}>
        Their GitHub login
      </label>
      <input id={id} className="input" autoComplete="off" spellCheck={false} placeholder="octocat" value={login} onChange={(e) => setLogin(e.target.value)} />
    </Frame>
  );
}

export function WithdrawDialog({ view, onClose }: DialogProps) {
  const withdraw = useDecisions((s) => s.withdraw);
  const { busy, error, run } = useRun(onClose);
  const [reason, setReason] = useState("");
  const id = useId();
  const d = view.decision;
  return (
    <Frame
      title={`Withdraw ${d.id}?`}
      description="It leaves every list and cannot come back. Its history stays."
      onClose={onClose}
      onSubmit={() => void run(() => withdraw(d.id, d.version, reason.trim() || null))}
      submit="Withdraw"
      danger
      busy={busy}
      error={error}
      disabled={d.together != null && !reason.trim()}
      size="sm"
    >
      <label className="dialog-label" htmlFor={id}>
        Why {d.together ? <span className="dim">(the others who decide it will read this)</span> : <span className="dim">(optional)</span>}
      </label>
      <textarea id={id} className="input dl-dialog__area" rows={2} value={reason} onChange={(e) => setReason(e.target.value)} />
    </Frame>
  );
}

export const NOT_A_DECISION_REASONS = ["The agent should take it itself", "Already decided", "Duplicate"];

export function NotADecisionDialog({ view, onClose }: DialogProps) {
  const mark = useDecisions((s) => s.notADecision);
  const { busy, error, run } = useRun(onClose);
  const [choice, setChoice] = useState(NOT_A_DECISION_REASONS[0]);
  const [other, setOther] = useState("");
  const d = view.decision;
  const reason = choice === "other" ? other.trim() : choice;
  return (
    <Frame
      title="Not a decision"
      description="Close it as a choice that did not need you. The reason guides agents and the sweeper next time."
      onClose={onClose}
      onSubmit={() => void run(() => mark(d.id, d.version, reason || null))}
      submit="Mark as not a decision"
      busy={busy}
      error={error}
      disabled={choice === "other" && !other.trim()}
    >
      <ReasonChoices name="dl-nad" reasons={NOT_A_DECISION_REASONS} choice={choice} onChoice={setChoice} other={other} onOther={setOther} />
    </Frame>
  );
}

/** A short list of reasons, plus one in the person's own words. */
export function ReasonChoices({
  name,
  reasons,
  choice,
  onChoice,
  other,
  onOther,
}: {
  name: string;
  reasons: string[];
  choice: string;
  onChoice(choice: string): void;
  other: string;
  onOther(text: string): void;
}) {
  const otherId = useId();
  return (
    <fieldset className="dl-reasons">
      <legend className="dialog-label">Why</legend>
      {reasons.map((r) => (
        <label key={r} className="dl-check">
          <input type="radio" name={name} checked={choice === r} onChange={() => onChoice(r)} />
          <span>{r}</span>
        </label>
      ))}
      <label className="dl-check">
        <input type="radio" name={name} checked={choice === "other"} onChange={() => onChoice("other")} />
        <span>Another reason</span>
      </label>
      {choice === "other" && (
        <>
          <label className="sr-only" htmlFor={otherId}>
            The reason
          </label>
          <input id={otherId} className="input" value={other} onChange={(e) => onOther(e.target.value)} autoFocus />
        </>
      )}
    </fieldset>
  );
}

export function ReplaceDialog({ view, onClose }: DialogProps) {
  const replace = useDecisions((s) => s.replace);
  const { busy, error, run } = useRun(onClose);
  const [by, setBy] = useState("");
  const [reason, setReason] = useState("");
  const id = useId();
  const whyId = useId();
  const d = view.decision;
  const valid = /^[DSL]-[1-9][0-9]*$/i.test(by.trim()) && (!d.together || reason.trim() !== "");
  return (
    <Frame
      title={`Replace ${d.id}`}
      description="Another decision takes its place. This one closes and points to it."
      onClose={onClose}
      onSubmit={() => void run(() => replace(d.id, d.version, by.trim().toUpperCase(), reason.trim() || null))}
      submit="Replace"
      busy={busy}
      error={error}
      disabled={!valid}
    >
      <label className="dialog-label" htmlFor={id}>
        Replaced by
      </label>
      <input id={id} className="input mono" autoComplete="off" spellCheck={false} placeholder="D-24" value={by} onChange={(e) => setBy(e.target.value)} />
      {d.together && (
        <>
          <label className="dialog-label" htmlFor={whyId}>
            Why <span className="dim">(the others who decide it will read this)</span>
          </label>
          <textarea id={whyId} className="input dl-dialog__area" rows={2} value={reason} onChange={(e) => setReason(e.target.value)} />
        </>
      )}
    </Frame>
  );
}

/** What changing who can read `d` to `to` means, for its decider and for the others. */
function readersChange(d: DecisionView["decision"], to: Visibility): string {
  if (isLocal(d)) {
    const who = to === "team" ? "Everyone on the team can read it" : "DCG team members can read it";
    return `${who} from now on, and that cannot be taken back. It gets a new number, and ${d.id} says which. Its grading, comments and history stay on this Mac.`;
  }
  if (to === "local") {
    return `You answer it on this Mac only, under a new number. In the team's register it is withdrawn: whoever can read it now still can, with its grading, comments and history. Threads and prepared work that others linked to it will not hear your answer.`;
  }
  if (to === "restricted") {
    return `Only DCG team members, ${d.decider} and ${d.filedBy.login} can read it from now on. For everyone else it is gone, and its answer is not posted on GitHub. What they read before, and what is already on GitHub or in a backup, stays.`;
  }
  return "Everyone on the team can read it from now on: the question, the options, the grading and the answer. They may keep what they read, even if you make it restricted again. Its history until now stays with those who can read it today.";
}

/** Changes who can read a decision, and says first what that means for the others. */
export function ChangeTypeDialog({ view, types, onClose, onChanged }: DialogProps & { types: readonly Visibility[]; onChanged(id: string): void }) {
  const changeType = useDecisions((s) => s.changeType);
  const { busy, error, run } = useRun(onClose);
  const name = useId();
  const d = view.decision;
  const now: Visibility = isLocal(d) ? "local" : isRestricted(d) ? "restricted" : "team";
  const [to, setTo] = useState<Visibility>(now);
  return (
    <Frame
      title={`Who can read ${d.id}?`}
      description={to === now ? "Choose who can read it from now on." : readersChange(d, to)}
      onClose={onClose}
      onSubmit={() =>
        void run(async () => {
          const changed = await changeType(d.id, d.version, to);
          onChanged(changed.decision.id);
        })
      }
      submit="Change who can read it"
      disabled={to === now}
      danger={to === "team"}
      busy={busy}
      error={error}
      size="sm"
    >
      <fieldset className="dl-readers">
        <legend className="dl-new__legend">Who can read it</legend>
        {types.map((type) => (
          <label key={type} className="dl-check">
            <input type="radio" name={name} checked={to === type} onChange={() => setTo(type)} />
            <span>{type === now ? `${READERS_TEXT[type].label} (now)` : READERS_TEXT[type].label}</span>
          </label>
        ))}
      </fieldset>
      {isLocal(d) && to !== "local" && <MoveWarnings decision={d} to={to} />}
    </Frame>
  );
}

export function AddOptionDialog({ view, onClose }: DialogProps) {
  const addOption = useDecisions((s) => s.addOption);
  const { busy, error, problems, run } = useRun(onClose);
  const d = view.decision;
  const [draft, setDraft] = useState<OptionDraft>(() => emptyOption(nextOptionId(d.options.map((o) => o.id))));
  return (
    <Frame
      title={`Add option ${draft.id}`}
      description="Anyone may propose one. A graded decision is graded again to cover it."
      onClose={onClose}
      onSubmit={() => void run(() => addOption(d.id, d.version, optionFromDraft(draft)))}
      submit="Add option"
      busy={busy}
      error={problems.length ? null : error}
      size="lg"
      disabled={!draft.title.trim()}
    >
      <OptionFields value={draft} onChange={setDraft} problems={problems} index={null} />
    </Frame>
  );
}

export function AddLinkDialog({ view, onClose }: DialogProps) {
  const addLink = useDecisions((s) => s.addLink);
  const { busy, error, problems, run } = useRun(onClose);
  const [kind, setKind] = useState<LinkKind>("pullRequest");
  const [text, setText] = useState("");
  const [direction, setDirection] = useState<Direction>("blocks");
  const [release, setRelease] = useState(false);
  const [nextStep, setNextStep] = useState(false);
  const [invalid, setInvalid] = useState<string | null>(null);
  const kindId = useId();
  const textId = useId();
  const d = view.decision;
  const submit = () => {
    const target = parseLinkInput(kind, text, { release, nextStep });
    if (typeof target === "string") {
      setInvalid(target);
      return;
    }
    setInvalid(null);
    void run(() => addLink(d.id, d.version, { target, direction, onChoice: [] }));
  };
  const problem = invalid ?? problems.find((p) => p.field.includes("target"))?.message ?? null;
  return (
    <Frame title="Add a link" onClose={onClose} onSubmit={submit} submit="Add link" busy={busy} error={problems.length ? null : error} disabled={!text.trim()}>
      <div className="seg dl-dialog__seg" role="group" aria-label="Which way">
        {(["blocks", "blockedBy"] as Direction[]).map((dir) => (
          <button key={dir} type="button" aria-pressed={direction === dir} onClick={() => setDirection(dir)}>
            {dir === "blocks" ? "It blocks this" : "It waits on this"}
          </button>
        ))}
      </div>
      <span className="sr-only">{DIRECTION_LABEL[direction]}</span>
      <label className="dialog-label" htmlFor={kindId}>
        What
      </label>
      <select id={kindId} className="input dl-dialog__select" value={kind} onChange={(e) => setKind(e.target.value as LinkKind)}>
        {(Object.keys(LINK_KIND_LABEL) as LinkKind[]).map((k) => (
          <option key={k} value={k}>
            {LINK_KIND_LABEL[k]}
          </option>
        ))}
      </select>
      <label className="dialog-label" htmlFor={textId}>
        {LINK_KIND_LABEL[kind]}
      </label>
      <input
        id={textId}
        className="input"
        autoComplete="off"
        spellCheck={false}
        placeholder={LINK_KIND_HINT[kind]}
        aria-invalid={problem ? true : undefined}
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      {kind === "epic" && (
        <>
          <label className="dl-check">
            <input type="checkbox" checked={release} onChange={(e) => setRelease(e.target.checked)} />
            <span>It is a release epic</span>
          </label>
          <label className="dl-check">
            <input type="checkbox" checked={nextStep} onChange={(e) => setNextStep(e.target.checked)} />
            <span>It holds up the epic's next step</span>
          </label>
        </>
      )}
      {problem && <p className="dialog-error">{problem}</p>}
    </Frame>
  );
}
