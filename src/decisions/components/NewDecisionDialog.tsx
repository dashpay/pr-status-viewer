// New decision: a dialog on a desktop, a sheet on a phone. The question, why
// it matters, the decider (the viewer by default), project and area, an
// optional importance of one's own, "cannot be undone", two or more options
// with pros and cons, one's own pick with a reason, links, a due date and,
// in the desktop app, "Only on this Mac". Filed from the inbox, it starts
// from the sweeper's proposal and confirms that draft.
//
// Every problem the backend returns is shown next to the field it names
// (`problems[].field`); the rest are listed above the buttons.

import { useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { useApp } from "../../state/store";
import { useIsPhone } from "../../lib/layout";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { DecisionView, Direction, InboxDraft, Level, NewDecision, NewLink, Problem, Visibility } from "../types";
import { LEVEL_LABEL, linkTargetText, READERS_TEXT, sameLogin, statusText } from "../lib/text";
import { LINK_KIND_HINT, LINK_KIND_LABEL, parseLinkInput, type LinkKind } from "../lib/linkInput";
import { useOpenDecision } from "../useNav";
import { NEEDS_ME } from "../nav";
import { emptyOption, nextOptionId, OptionFields, optionDraftFrom, optionFromDraft, type OptionDraft } from "./OptionFields";
import "./NewDecisionDialog.css";

/** A key made once per form, sent with every retry, so a retry never files twice. */
export function newIdempotencyKey(): string {
  const c = typeof crypto !== "undefined" ? (crypto as Crypto & { randomUUID?: () => string }) : undefined;
  if (c?.randomUUID) return `ui-${c.randomUUID()}`;
  return `ui-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}

/** The fields a problem path names: `options[1].title` -> `options[1]`, `filing.question` -> `question`. */
export function problemField(field: string): string {
  return field.replace(/^filing\./, "");
}

const LEVELS: Level[] = ["critical", "high", "medium", "low"];

function dayOf(iso: string | null): string {
  if (!iso) return "";
  const t = new Date(iso);
  return Number.isNaN(t.getTime()) ? "" : `${t.getFullYear()}-${String(t.getMonth() + 1).padStart(2, "0")}-${String(t.getDate()).padStart(2, "0")}`;
}

export function NewDecisionDialog({ draft, onClose }: { draft?: InboxDraft; onClose(): void }) {
  const me = useDecisions((s) => s.me?.login ?? "");
  const features = useDecisions((s) => s.features);
  const file = useDecisions((s) => s.file);
  const confirmDraft = useDecisions((s) => s.confirmDraft);
  const find = useDecisions((s) => s.find);
  const projects = useApp((s) => s.config?.projects);
  const isPhone = useIsPhone();
  const openDecision = useOpenDecision();
  const proposal = draft?.filing;

  const [key] = useState(newIdempotencyKey);
  const [question, setQuestion] = useState(proposal?.question ?? "");
  const [why, setWhy] = useState(proposal?.whyItMatters ?? "");
  const [decider, setDecider] = useState(proposal?.decider ?? me);
  // Who the viewer is may arrive after the form opens; it is the decider until someone types another.
  const [deciderTyped, setDeciderTyped] = useState(false);
  useEffect(() => {
    if (!deciderTyped && !decider && me) setDecider(me);
  }, [me, decider, deciderTyped]);
  const [project, setProject] = useState(proposal?.project ?? "");
  const [area, setArea] = useState(proposal?.area ?? "");
  const [level, setLevel] = useState<Level | "">("");
  const [cannotBeUndone, setCannotBeUndone] = useState(proposal?.cannotBeUndone ?? false);
  const [options, setOptions] = useState<OptionDraft[]>(() => {
    const given = proposal?.options.map(optionDraftFrom) ?? [];
    while (given.length < 2) given.push(emptyOption(nextOptionId(given.map((o) => o.id))));
    return given;
  });
  const [pick, setPick] = useState(proposal?.authorPick?.option ?? "");
  const [pickReason, setPickReason] = useState(proposal?.authorPick?.reason ?? "");
  const [links, setLinks] = useState<NewLink[]>(proposal?.links ?? []);
  const [due, setDue] = useState(dayOf(proposal?.dueAt ?? null));
  const offerLocal = features.local && !isPhone;
  // A draft keeps the type it came with: an agent that called something
  // restricted must not have it shown to the whole team by a press on "File".
  const [readers, setReaders] = useState<Visibility>(() => {
    const given = proposal?.visibility ?? "team";
    return given === "local" && !offerLocal ? "restricted" : given;
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [similar, setSimilar] = useState<DecisionView[]>([]);
  const base = useId();

  const deciderIsMe = sameLogin(decider.trim().replace(/^@/, ""), me);

  // Similar questions, so the same one is not filed twice.
  useEffect(() => {
    const text = question.trim();
    if (text.length < 8) {
      setSimilar([]);
      return;
    }
    let live = true;
    const t = setTimeout(() => {
      find(text)
        .then((found) => live && setSimilar(found.slice(0, 3)))
        .catch(() => live && setSimilar([]));
    }, 400);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [question, find]);

  const byField = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of problems) {
      const f = problemField(p.field);
      if (!map.has(f)) map.set(f, p.message);
    }
    return map;
  }, [problems]);
  const known = (f: string) =>
    /^(question|whyItMatters|decider|project|area|dueAt|visibility|authorPick\.(option|reason))$/.test(f) ||
    /^options\[\d+\]\.(title|whatItMeans|whatHappensNext|pros|cons|id)/.test(f) ||
    /^links\[\d+\]/.test(f);
  const otherProblems = problems.filter((p) => !known(problemField(p.field)));
  const optionProblems = problems.map((p) => ({ ...p, field: problemField(p.field) }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    setProblems([]);
    const [y, m, d] = due.split("-").map(Number);
    const filing: NewDecision = {
      question: question.trim(),
      whyItMatters: why.trim(),
      decider: decider.trim().replace(/^@/, "") || null,
      project: project.trim() || null,
      area: area.trim() || null,
      cannotBeUndone,
      // The form has no control for it: a draft keeps what its thread said.
      gradingDepth: proposal?.gradingDepth ?? "full",
      options: options.map(optionFromDraft),
      authorPick: pick ? { option: pick, reason: pickReason.trim() } : null,
      links,
      linkedDecisions: proposal?.linkedDecisions ?? [],
      readAt: proposal?.readAt ?? [],
      dueAt: due ? new Date(y, m - 1, d, 12).toISOString() : null,
      visibility: readers,
    };
    const ownLevel = level && deciderIsMe ? level : null;
    try {
      const view = draft ? await confirmDraft(draft, filing, ownLevel) : await file(key, filing, ownLevel);
      onClose();
      openDecision(view.decision.id, NEEDS_ME);
    } catch (err) {
      const e2 = toDecisionsError(err);
      setProblems(e2.problems);
      setError(e2.problems.length ? null : e2.message);
      setBusy(false);
    }
  };

  const id = (name: string) => `${base}-${name}`;
  const fieldProblem = (name: string) => byField.get(name);
  const described = (name: string, hint?: boolean) =>
    [hint ? `${id(name)}-hint` : null, fieldProblem(name) ? `${id(name)}-problem` : null].filter(Boolean).join(" ") || undefined;
  const problemLine = (name: string) =>
    fieldProblem(name) ? (
      <span className="dialog-error" id={`${id(name)}-problem`}>
        {fieldProblem(name)}
      </span>
    ) : null;

  return (
    <Dialog
      title={draft ? "File this draft" : "New decision"}
      description={draft ? `From thread ${draft.sourceThread}. Complete it, then file it.` : "A choice that is yours, or someone's on the team, to take."}
      onClose={onClose}
      size="lg"
    >
      <form className="dl-new" onSubmit={(e) => void submit(e)} noValidate>
        <div className="dialog-body dl-new__body">
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("question")}>
              Question
            </label>
            <input
              id={id("question")}
              className="input"
              placeholder="One plain sentence ending in a question mark"
              value={question}
              aria-invalid={fieldProblem("question") ? true : undefined}
              aria-describedby={described("question")}
              onChange={(e) => setQuestion(e.target.value)}
            />
            {problemLine("question")}
            {similar.length > 0 && (
              <div className="dl-new__similar" role="status">
                <span className="dim">Already in the register:</span>
                <ul>
                  {similar.map((v) => (
                    <li key={v.decision.id}>
                      <button
                        type="button"
                        className="dl-textlink"
                        onClick={() => {
                          onClose();
                          openDecision(v.decision.id, NEEDS_ME);
                        }}
                      >
                        <span className="mono">{v.decision.id}</span> {v.decision.question}
                      </button>{" "}
                      <span className="dim">({statusText(v.decision.status)})</span>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </div>
          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("whyItMatters")}>
              Why it matters
            </label>
            <textarea
              id={id("whyItMatters")}
              className="input"
              rows={2}
              placeholder="One or two sentences for someone who has not read the code"
              value={why}
              aria-invalid={fieldProblem("whyItMatters") ? true : undefined}
              aria-describedby={described("whyItMatters")}
              onChange={(e) => setWhy(e.target.value)}
            />
            {problemLine("whyItMatters")}
          </div>
          <div className="dl-field-row">
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("decider")}>
                Decider
              </label>
              <input
                id={id("decider")}
                className="input"
                autoComplete="off"
                spellCheck={false}
                value={decider}
                aria-invalid={fieldProblem("decider") ? true : undefined}
                aria-describedby={described("decider", true)}
                onChange={(e) => {
                  setDeciderTyped(true);
                  setDecider(e.target.value);
                }}
              />
              <span className="dl-field__hint dim" id={`${id("decider")}-hint`}>
                The one person whose call it is
              </span>
              {problemLine("decider")}
            </div>
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("project")}>
                Project
              </label>
              <input
                id={id("project")}
                className="input"
                list={projects?.length ? id("projects") : undefined}
                placeholder="owner/name"
                autoComplete="off"
                spellCheck={false}
                value={project}
                aria-invalid={fieldProblem("project") ? true : undefined}
                aria-describedby={described("project")}
                onChange={(e) => setProject(e.target.value)}
              />
              {projects && projects.length > 0 && (
                <datalist id={id("projects")}>
                  {projects.map((p) => (
                    <option key={p} value={p} />
                  ))}
                </datalist>
              )}
              {problemLine("project")}
            </div>
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("area")}>
                Area
              </label>
              <input
                id={id("area")}
                className="input"
                placeholder="sdk"
                autoComplete="off"
                value={area}
                aria-invalid={fieldProblem("area") ? true : undefined}
                aria-describedby={described("area")}
                onChange={(e) => setArea(e.target.value)}
              />
              {problemLine("area")}
            </div>
          </div>
          <div className="dl-field-row">
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("level")}>
                Importance
              </label>
              <select
                id={id("level")}
                className="input"
                value={deciderIsMe ? level : ""}
                disabled={!deciderIsMe}
                aria-describedby={`${id("level")}-hint`}
                onChange={(e) => setLevel(e.target.value as Level | "")}
              >
                <option value="">By the rules</option>
                {LEVELS.map((l) => (
                  <option key={l} value={l}>
                    {LEVEL_LABEL[l]}
                  </option>
                ))}
              </select>
              <span className="dl-field__hint dim" id={`${id("level")}-hint`}>
                {deciderIsMe ? "Wins over the rules while it is set" : "Only the decider can set it"}
              </span>
            </div>
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("dueAt")}>
                Due <span className="dim">(optional)</span>
              </label>
              <input
                id={id("dueAt")}
                className="input"
                type="date"
                value={due}
                aria-invalid={fieldProblem("dueAt") ? true : undefined}
                aria-describedby={described("dueAt")}
                onChange={(e) => setDue(e.target.value)}
              />
              {problemLine("dueAt")}
            </div>
          </div>
          <label className="dl-check">
            <input type="checkbox" checked={cannotBeUndone} onChange={(e) => setCannotBeUndone(e.target.checked)} />
            <span>Cannot be undone: consensus rules, a shipped protocol version, public interfaces, cryptography or fees</span>
          </label>

          <fieldset className="dl-new__options">
            <legend className="dl-new__legend">Options</legend>
            <p className="dl-field__hint dim">At least two. "Do nothing" and "decide later" count.</p>
            {fieldProblem("options") && <span className="dialog-error">{fieldProblem("options")}</span>}
            {options.map((o, i) => (
              <section key={i} className="dl-new__option" aria-label={`Option ${o.id}`}>
                <div className="dl-new__option-head">
                  <span className="dl-new__option-id mono">{o.id}</span>
                  {options.length > 2 && (
                    <button
                      type="button"
                      className="btn ghost"
                      onClick={() => {
                        setOptions(options.filter((_, j) => j !== i));
                        if (pick === o.id) setPick("");
                      }}
                    >
                      Remove option {o.id}
                    </button>
                  )}
                </div>
                <OptionFields value={o} onChange={(next) => setOptions(options.map((x, j) => (j === i ? next : x)))} problems={optionProblems} index={i} />
              </section>
            ))}
            <button type="button" className="btn dl-new__add" onClick={() => setOptions([...options, emptyOption(nextOptionId(options.map((o) => o.id)))])}>
              Add an option
            </button>
          </fieldset>

          <div className="dl-field">
            <label className="dialog-label" htmlFor={id("pick")}>
              Your pick <span className="dim">(optional)</span>
            </label>
            <select id={id("pick")} className="input" value={pick} onChange={(e) => setPick(e.target.value)}>
              <option value="">No pick</option>
              {options.map((o) => (
                <option key={o.id} value={o.id}>
                  {o.id}
                  {o.title.trim() ? `: ${o.title.trim()}` : ""}
                </option>
              ))}
            </select>
            {problemLine("authorPick.option")}
          </div>
          {pick && (
            <div className="dl-field">
              <label className="dialog-label" htmlFor={id("authorPick.reason")}>
                Why that one
              </label>
              <textarea
                id={id("authorPick.reason")}
                className="input"
                rows={2}
                value={pickReason}
                aria-invalid={fieldProblem("authorPick.reason") ? true : undefined}
                aria-describedby={described("authorPick.reason")}
                onChange={(e) => setPickReason(e.target.value)}
              />
              <span className="dl-field__hint dim">The grader does not see it, so its grades are its own.</span>
              {problemLine("authorPick.reason")}
            </div>
          )}

          <LinksEditor links={links} onChange={setLinks} problems={problems} />

          <fieldset className="dl-readers">
            <legend className="dl-new__legend">Who can read it</legend>
            {(["team", "restricted", "local"] as const)
              .filter((type) => type !== "local" || offerLocal)
              .map((type) => (
                <label key={type} className="dl-check">
                  <input type="radio" name={`${base}-readers`} checked={readers === type} onChange={() => setReaders(type)} />
                  <span>
                    {READERS_TEXT[type].label}
                    <span className="dl-field__hint dim"> {READERS_TEXT[type].hint}</span>
                  </span>
                </label>
              ))}
          </fieldset>

          {(error || otherProblems.length > 0) && (
            <div className="dl-new__problems" role="alert">
              {error && <p className="dialog-error">{error}</p>}
              {otherProblems.map((p, i) => (
                <p key={i} className="dialog-error">
                  {p.message}
                </p>
              ))}
            </div>
          )}
          {problems.length > 0 && !error && otherProblems.length === 0 && (
            <p className="dialog-error" role="alert">
              {problems.length === 1 ? "One thing needs fixing; it is marked above." : `${problems.length} things need fixing; each is marked above.`}
            </p>
          )}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={busy}>
            {busy ? "Filing…" : draft ? "File it" : "File the decision"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function LinksEditor({ links, onChange, problems }: { links: NewLink[]; onChange(links: NewLink[]): void; problems: Problem[] }) {
  const [kind, setKind] = useState<LinkKind>("pullRequest");
  const [text, setText] = useState("");
  const [direction, setDirection] = useState<Direction>("blocks");
  const [invalid, setInvalid] = useState<string | null>(null);
  const base = useId();
  const add = () => {
    const target = parseLinkInput(kind, text);
    if (typeof target === "string") {
      setInvalid(target);
      return;
    }
    setInvalid(null);
    onChange([...links, { target, direction, onChoice: [] }]);
    setText("");
  };
  const linkProblem = (i: number) => problems.find((p) => problemField(p.field).startsWith(`links[${i}]`))?.message;
  return (
    <fieldset className="dl-new__links">
      <legend className="dl-new__legend">Links</legend>
      <p className="dl-field__hint dim">What it blocks, or waits on: pull requests, issues, epics, T3 Code threads, other decisions.</p>
      {links.length > 0 && (
        <ul className="dl-new__link-list">
          {links.map((l, i) => (
            <li key={i}>
              <span>
                {l.direction === "blocks" ? "Blocks" : "Waits on"} {linkTargetText(l.target)}
              </span>
              <button type="button" className="btn ghost" onClick={() => onChange(links.filter((_, j) => j !== i))}>
                Remove
              </button>
              {linkProblem(i) && <span className="dialog-error">{linkProblem(i)}</span>}
            </li>
          ))}
        </ul>
      )}
      <div className="dl-new__link-add">
        <label className="sr-only" htmlFor={`${base}-dir`}>
          Which way
        </label>
        <select id={`${base}-dir`} className="input" value={direction} onChange={(e) => setDirection(e.target.value as Direction)}>
          <option value="blocks">It blocks</option>
          <option value="blockedBy">It waits on</option>
        </select>
        <label className="sr-only" htmlFor={`${base}-kind`}>
          What
        </label>
        <select id={`${base}-kind`} className="input" value={kind} onChange={(e) => setKind(e.target.value as LinkKind)}>
          {(Object.keys(LINK_KIND_LABEL) as LinkKind[]).map((k) => (
            <option key={k} value={k}>
              {LINK_KIND_LABEL[k]}
            </option>
          ))}
        </select>
        <label className="sr-only" htmlFor={`${base}-text`}>
          {LINK_KIND_LABEL[kind]}
        </label>
        <input
          id={`${base}-text`}
          className="input"
          placeholder={LINK_KIND_HINT[kind]}
          autoComplete="off"
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              add();
            }
          }}
        />
        <button type="button" className="btn" disabled={!text.trim()} onClick={add}>
          Add link
        </button>
      </div>
      {invalid && <span className="dialog-error">{invalid}</span>}
    </fieldset>
  );
}
