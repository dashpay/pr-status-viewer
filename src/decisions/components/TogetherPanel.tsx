// "Deciding together" on a decision's page: where it stands, what each party
// chose, the override when one is asked for, and what the viewer can do now.
// Where it stands, who can be waited for, what would be final and whether an
// override can be asked for are the backend's `TogetherView`, shown as sent.
// After the final decision the choices stay, as the record of it.

import { useEffect, useId, useState } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { exactLocal, relativeAgo } from "../../lib/format";
import { toDecisionsError } from "../api";
import { answerText, sameLogin } from "../lib/text";
import { partiesOf, TOGETHER_LABEL, togetherSentence } from "../lib/togetherText";
import { CHANGED_NOTICE, useDecisions } from "../state/store";
import type { Answer, DecisionView, Person, TogetherStep } from "../types";
import "./TogetherPanel.css";

type Open = "choose" | "ask" | "agree" | "refuse" | "final" | null;

/**
 * What waits for the viewer in deciding together, for the bar at the foot of a phone's screen: the panel itself is
 * further down the page. The answer to an override is given in the panel, beside its reason and with both answers.
 */
function nextStep(view: DecisionView, me: string | null): "choose" | "final" | "override" | null {
  const { together } = view.decision;
  const live = view.together;
  if (!together || !live) return null;
  const isParty = partiesOf(view.decision).some((who) => sameLogin(who, me));
  if (isParty && live.finalAnswer) return "final";
  if (isParty && !together.choices.some((c) => sameLogin(c.by, me))) return "choose";
  const asked = live.state === "overrideAsked" ? together.overrideAsked : null;
  if (asked?.asked.some((who) => sameLogin(who, me)) && !asked.answers.some((a) => sameLogin(a.by, me))) return "override";
  return null;
}

/** The viewer's next step in deciding together as one button, or nothing when nothing waits for them. */
export function TogetherBarButton({ view }: { view: DecisionView }) {
  const me = useDecisions((s) => s.me?.login ?? null);
  const [open, setOpen] = useState<"choose" | "final" | null>(null);
  const next = nextStep(view, me);
  return (
    <>
      {next && (
        <button
          type="button"
          className="btn primary"
          onClick={() => (next === "override" ? document.getElementById(TITLE_ID)?.scrollIntoView({ block: "start" }) : setOpen(next))}
        >
          {next === "final" ? "Make the final decision" : next === "choose" ? "Choose" : "See the override"}
        </button>
      )}
      {open && <StepDialog key={open} kind={open} view={view} onClose={() => setOpen(null)} />}
    </>
  );
}

const TITLE_ID = "dl-together-title";

export function TogetherPanel({ view, now }: { view: DecisionView; now: number }) {
  const d = view.decision;
  const me = useDecisions((s) => s.me?.login ?? null);
  const decideTogether = useDecisions((s) => s.decideTogether);
  const [open, setOpen] = useState<Open>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const together = d.together;
  if (!together) return null;

  const live = view.together ?? null;
  const parties = partiesOf(d);
  const isParty = parties.some((p) => sameLogin(p, me));
  const isDecider = sameLogin(d.decider, me);
  const mine = together.choices.find((c) => sameLogin(c.by, me));
  const asked = together.overrideAsked ?? null;
  const running = live?.state === "overrideAsked" || live?.state === "overrideAgreed";
  const wasAsked = asked != null && asked.asked.some((who) => sameLogin(who, me));
  const myAnswer = asked?.answers.find((a) => sameLogin(a.by, me));

  const remove = async (login: string) => {
    setBusy(true);
    setError(null);
    try {
      await decideTogether(d.id, d.version, { step: "remove", login });
    } catch (e) {
      setError(toDecisionsError(e).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="dl-section dl-together" aria-labelledby={TITLE_ID}>
      <h3 className="dl-section__title" id={TITLE_ID}>
        Deciding together
      </h3>
      {live && (
        <div className={`dl-together__state ${live.state}`} role="status">
          <strong>{TOGETHER_LABEL[live.state]}</strong>
          <span>{togetherSentence(d, live, me)}</span>
        </div>
      )}
      <ul className="dl-together__parties" aria-label="What each person chose">
        {parties.map((who) => {
          const choice = together.choices.find((c) => sameLogin(c.by, who));
          return (
            <li key={who} className="dl-together__party">
              <span className="dl-together__who">
                {sameLogin(who, me) ? `You (${who})` : who}
                {sameLogin(who, d.decider) && <span className="dim"> · decider</span>}
              </span>
              <span className="dl-together__choice selectable">
                {choice ? answerText(choice.answer, d) : <span className="dim">Has not chosen</span>}
                {choice && (
                  <span className="dim" title={exactLocal(choice.at) ?? undefined}>
                    {" "}
                    · {relativeAgo(choice.at, now)}
                  </span>
                )}
                {choice?.note && <span className="dl-together__note">{choice.note}</span>}
              </span>
              {live && !running && isDecider && !choice && !sameLogin(who, d.decider) && (
                <button type="button" className="btn ghost" disabled={busy} onClick={() => void remove(who)} aria-label={`Take ${who} out`}>
                  Take out
                </button>
              )}
            </li>
          );
        })}
      </ul>

      {asked && (running || !live) && (
        <div className="dl-together__override">
          <p>
            <strong>{sameLogin(asked.by, me) ? "You" : asked.by} asked for an override</strong> to make option {asked.option} final:{" "}
            <span className="selectable">{asked.reason}</span>
          </p>
          <ul aria-label="What the override group said">
            {asked.asked.map((who) => {
              const said = asked.answers.find((a) => sameLogin(a.by, who));
              return (
                <li key={who}>
                  {sameLogin(who, me) ? "You" : who}: {said ? (said.agrees ? "agreed" : "refused") : <span className="dim">no answer yet</span>}
                  {said?.note && <span className="selectable"> · {said.note}</span>}
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {live?.state === "deadlock" && live.overrideBlocked && <p className="dl-together__hint dim">No override yet: {live.overrideBlocked}</p>}

      {live && (isParty || (running && wasAsked)) && (
        <div className="dl-together__actions">
          {isParty && live.finalAnswer && (
            <button type="button" className="btn primary" onClick={() => setOpen("final")}>
              Make the final decision
            </button>
          )}
          {isParty && (
            <button type="button" className={mine ? "btn" : "btn primary"} onClick={() => setOpen("choose")}>
              {mine ? "Change your choice" : "Choose"}
            </button>
          )}
          {isParty && live.canOverride && (
            <button type="button" className="btn" onClick={() => setOpen("ask")}>
              Ask for an override
            </button>
          )}
          {live.state === "overrideAsked" && wasAsked && !myAnswer?.agrees && (
            <button type="button" className="btn primary" onClick={() => setOpen("agree")}>
              Agree to the override
            </button>
          )}
          {live.state === "overrideAsked" && wasAsked && myAnswer?.agrees !== false && (
            <button type="button" className="btn" onClick={() => setOpen("refuse")}>
              Refuse it
            </button>
          )}
        </div>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
      {open && <StepDialog key={open} kind={open} view={view} onClose={() => setOpen(null)} />}
    </section>
  );
}

const TITLES: Record<NonNullable<Open>, { title: string; submit: string }> = {
  choose: { title: "Your choice", submit: "Save your choice" },
  ask: { title: "Ask for an override", submit: "Ask the override group" },
  agree: { title: "Agree to the override", submit: "Agree" },
  refuse: { title: "Refuse the override", submit: "Refuse" },
  final: { title: "Make the final decision", submit: "Make it final" },
};

/** One step, with what it means, its note or reason, and the backend's refusal as it says it. */
function StepDialog({ kind, view, onClose }: { kind: NonNullable<Open>; view: DecisionView; onClose(): void }) {
  const d = view.decision;
  const me = useDecisions((s) => s.me?.login ?? null);
  const decideTogether = useDecisions((s) => s.decideTogether);
  const latest = useDecisions((s) => s.views[d.id] ?? view);
  const mine = d.together?.choices.find((c) => sameLogin(c.by, me));
  // Somebody else's own words can only be agreed with as they are.
  const words = (d.together?.choices ?? []).filter((c) => c.answer.kind === "other" && !sameLogin(c.by, me));
  const [choice, setChoice] = useState(mine ? (mine.answer.kind === "option" ? mine.answer.option : "other") : "");
  const [text, setText] = useState(mine?.answer.kind === "other" ? mine.answer.text : "");
  const [note, setNote] = useState(kind === "choose" ? (mine?.note ?? "") : "");
  const [typed, setTyped] = useState("");
  const [version, setVersion] = useState(d.version);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const noteId = useId();
  const textId = useId();
  const typedId = useId();
  const final = latest.together?.finalAnswer ?? null;
  const word = final?.kind === "option" ? final.option : "decide";
  const option = kind === "ask" ? view.together?.canOverride : d.together?.overrideAsked?.option;

  const answer = (): Answer => {
    if (choice === "other") return { kind: "other", text: text.trim() };
    if (choice.startsWith("same:")) return words[Number(choice.slice(5))].answer;
    return { kind: "option", option: choice };
  };
  const step = (): TogetherStep => {
    const said = note.trim() || null;
    switch (kind) {
      case "choose":
        return { step: "choose", answer: answer(), note: said };
      case "ask":
        return { step: "askOverride", option: option ?? "", reason: note.trim() };
      case "agree":
      case "refuse":
        return { step: "answerOverride", agrees: kind === "agree", note: said };
      case "final":
        return { step: "makeFinal", note: said };
    }
  };
  const ready =
    kind === "choose"
      ? choice !== "" && (choice !== "other" || text.trim() !== "")
      : kind === "ask"
        ? note.trim() !== ""
        : kind === "final"
          ? final != null && (!d.cannotBeUndone || typed.trim().toLowerCase() === word.toLowerCase())
          : true;

  const send = async () => {
    setBusy(true);
    setError(null);
    try {
      await decideTogether(d.id, version, step());
      onClose();
    } catch (e) {
      const refused = toDecisionsError(e);
      setError(refused.code === "version_conflict" ? `${CHANGED_NOTICE} Check it, then try again.` : refused.message);
      if (refused.currentVersion != null) setVersion(refused.currentVersion);
      setBusy(false);
    }
  };

  return (
    <Dialog title={TITLES[kind].title} description={d.question} onClose={onClose} size="lg">
      <form
        className="dl-dialog-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && !busy) void send();
        }}
      >
        <div className="dialog-body dl-dialog">
          {kind === "choose" && (
            <>
              <p className="dl-together__text">It is not final, and nothing runs. You can change it until the final decision is made.</p>
              <fieldset className="dl-together__choices">
                <legend className="dialog-label">What you would decide</legend>
                {d.options.map((o) => (
                  <label key={o.id} className="dl-check">
                    <input type="radio" name="dl-together" checked={choice === o.id} onChange={() => setChoice(o.id)} />
                    <span>
                      <span className="mono">{o.id}</span> {o.title}
                    </span>
                  </label>
                ))}
                {words.map((c, i) => (
                  <label key={c.by} className="dl-check">
                    <input type="radio" name="dl-together" checked={choice === `same:${i}`} onChange={() => setChoice(`same:${i}`)} />
                    <span>
                      The same as {c.by}: {answerText(c.answer, d)}
                    </span>
                  </label>
                ))}
                <label className="dl-check">
                  <input type="radio" name="dl-together" checked={choice === "other"} onChange={() => setChoice("other")} />
                  <span>Another answer</span>
                </label>
              </fieldset>
              {choice === "other" && (
                <>
                  <label className="dialog-label" htmlFor={textId}>
                    Your answer, in your words
                  </label>
                  <textarea id={textId} className="input dl-dialog__area" rows={3} value={text} onChange={(e) => setText(e.target.value)} />
                </>
              )}
            </>
          )}
          {kind === "ask" && (
            <p className="dl-together__text">
              The grader picked option {option}. The people who may agree to an override are asked to make it final, though not everyone chose it. If
              a choice, an option or the grader's pick changes meanwhile, it has to be asked for again.
            </p>
          )}
          {kind === "agree" && (
            <p className="dl-together__text">
              You agree to make option {option} final, against the choice of someone who decides this. {d.together?.overrideAsked?.by} gives this
              reason: {d.together?.overrideAsked?.reason}
            </p>
          )}
          {kind === "refuse" && <p className="dl-together__text">You can change your mind while it is asked for.</p>}
          {kind === "final" && (
            <p className="dl-together__text">
              {final ? (
                <>
                  The answer is <strong>{answerText(final, d)}</strong>. Nobody can change their choice after this. What it runs is shown next, and
                  waits until one of you confirms it.
                </>
              ) : (
                "It changed: there is no answer to make final any more."
              )}
            </p>
          )}
          <label className="dialog-label" htmlFor={noteId}>
            {kind === "ask" ? "Why" : "Note"} {kind !== "ask" && <span className="dim">(optional)</span>}
          </label>
          <textarea id={noteId} className="input dl-dialog__area" rows={2} value={note} onChange={(e) => setNote(e.target.value)} />
          {kind === "final" && final && d.cannotBeUndone && (
            <>
              <label className="dialog-label" htmlFor={typedId}>
                This decision cannot be undone. Type {word} to make it final.
              </label>
              <input id={typedId} className="input" autoComplete="off" spellCheck={false} value={typed} onChange={(e) => setTyped(e.target.value)} />
            </>
          )}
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
          <button type="submit" className="btn primary" disabled={!ready || busy}>
            {busy ? "Working…" : TITLES[kind].submit}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** Picks a colleague from the people who may sign in. */
export function InvolveDialog({ view, onClose }: { view: DecisionView; onClose(): void }) {
  const d = view.decision;
  const listPeople = useDecisions((s) => s.people);
  const decideTogether = useDecisions((s) => s.decideTogether);
  const [people, setPeople] = useState<Person[] | null>(null);
  const [login, setLogin] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const id = useId();
  useEffect(() => {
    listPeople()
      .then(setPeople)
      .catch((e: unknown) => setError(toDecisionsError(e).message));
  }, [listPeople]);
  const others = (people ?? []).filter((p) => !partiesOf(d).some((party) => sameLogin(party, p.login)));
  const send = async () => {
    setBusy(true);
    setError(null);
    try {
      await decideTogether(d.id, d.version, { step: "involve", login });
      onClose();
    } catch (e) {
      const refused = toDecisionsError(e);
      setError(refused.code === "version_conflict" ? CHANGED_NOTICE : refused.message);
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Involve colleague"
      description="They choose too, and it is not final until you all agree and one of you makes the final decision. You cannot answer it alone after this."
      onClose={onClose}
      size="md"
    >
      <form
        className="dl-dialog-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (login && !busy) void send();
        }}
      >
        <div className="dialog-body dl-dialog">
          <label className="dialog-label" htmlFor={id}>
            Colleague
          </label>
          <select id={id} className="input" value={login} disabled={!people} onChange={(e) => setLogin(e.target.value)}>
            <option value="">{people ? "Choose someone" : "Loading…"}</option>
            {others.map((p) => (
              <option key={p.login} value={p.login}>
                {p.login}
              </option>
            ))}
          </select>
          <p className="dl-together__text dim">You can take them out again until they have chosen.</p>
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
          <button type="submit" className="btn primary" disabled={!login || busy}>
            {busy ? "Working…" : "Involve"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
