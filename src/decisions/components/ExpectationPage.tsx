// One expectation: what is expected and how it stands, and "Set by an
// agent" with where it came from when one set it; the date, with the
// first date when it moved and by how much it is late; who expects it of
// whom; why; what it is about, as links; the expectation it serves. Then
// "Your move", the moves the backend offers the viewer, and "Agent", where
// the viewer can have a T3 Code thread work on one that is expected of them
// (`TaskAgent.tsx`, desktop app only). Below: the exchange,
// oldest first, each step as one plain sentence; the sub-expectations; and,
// when it is at risk, late, met late or not met, why: the trace down to
// where it slipped first.
//
// Nothing here decides a rule. How it stands, whose answer it waits on and
// the viewer's moves are the backend's view; the trace is the backend's.

import { useEffect, useId } from "react";
import { TRACED_STANDINGS, useDecisions } from "../state/store";
import type { About, Cause, Expectation, ExpectationView, Trace, TraceStep } from "../types";
import {
  ABOUT_KIND_LABEL,
  TROUBLE_LABEL,
  aboutUrl,
  answersFor,
  betweenText,
  dayText,
  isOpenExpectation,
  lateText,
  partyTextFor,
  setByAgentSource,
  setByAgentText,
  setByAgentTitle,
  stepAgent,
  stepAgentTitle,
  stepSentence,
  waitsOnText,
} from "../lib/expectationText";
import { sameLogin } from "../lib/text";
import { exactLocal, relativeAgo } from "../../lib/format";
import { focusIsBusy, isDialogActive } from "../../lib/keys";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { AnswerOverdueTag, SetByAgentTag, StandingPill } from "./Marks";
import { ExpectationRow } from "./ExpectationRow";
import { YourMove } from "./ExpectationMoves";
import { TaskAgent } from "./TaskAgent";
import { PhoneScreen } from "./PhoneScreen";
import { ExternalLink } from "./PrLine";
import "./DecisionPage.css";
import "./ExpectationPage.css";

interface ExpectationPageProps {
  id: string;
  /** Where Back goes, in words: "Expectations". */
  backLabel: string;
  onBack(): void;
  onOpenExpectation(id: string): void;
  onOpenDecision(id: string): void;
}

export function ExpectationPage({ id, backLabel, onBack, onOpenExpectation, onOpenDecision }: ExpectationPageProps) {
  const isPhone = useIsPhone();
  const load = useDecisions((s) => s.loadExpectation);
  const changes = useDecisions((s) => s.expectationChanges);
  const view = useDecisions(
    (s) =>
      s.expectations[id] ??
      s.expectationList.items.find((v) => v.expectation.id === id) ??
      s.needsMeExpectations.find((v) => v.expectation.id === id),
  );
  const missing = useDecisions((s) => s.expectationMissing[id]);

  // Read it when it opens, and again whenever any expectation changes: one
  // beneath it may have slipped, which changes how this one stands.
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
    <ExpectationBody view={view} onOpenExpectation={onOpenExpectation} onOpenDecision={onOpenDecision} />
  ) : (
    <p className="dl-page__wait" role="status">
      {missing ?? "Loading the expectation…"}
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
    <article className="dl-page" aria-label={`Expectation ${id}`}>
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

function ExpectationBody({
  view,
  onOpenExpectation,
  onOpenDecision,
}: {
  view: ExpectationView;
  onOpenExpectation(id: string): void;
  onOpenDecision(id: string): void;
}) {
  const e = view.expectation;
  const me = useDecisions((s) => s.me?.login ?? null);
  const notice = useDecisions((s) => s.expectationNotices[e.id]);
  const dismissNotice = useDecisions((s) => s.dismissExpectationNotice);
  const subs = useDecisions((s) => s.subExpectations[e.id]);
  const trace = useDecisions((s) => s.traces[e.id]);
  const traceMissing = useDecisions((s) => s.traceMissing[e.id]);
  const parent = useDecisions((s) => (e.parent ? s.expectations[e.parent] : undefined));
  const setDialog = useDecisions((s) => s.setDialog);
  const now = useNow();

  const late = lateText(view);
  const waits = waitsOnText(view, me);
  const ofMe = sameLogin(answersFor(e.expectedOf), me);
  const canAddSub = ofMe && isOpenExpectation(e.state);
  const offered = e.state.state === "countered" ? e.state.due : null;
  const traced = TRACED_STANDINGS.includes(view.standing);

  return (
    <div className="dl-body ex-body">
      <header className="dl-head">
        <div className="dl-head__marks">
          <span className="mono dl-head__id selectable">{e.id}</span>
          <StandingPill standing={view.standing} />
          {view.responseOverdue && <AnswerOverdueTag />}
          {e.setByAgent && <SetByAgentTag title={setByAgentTitle(e, me)} />}
        </div>
        <h2 className="dl-head__question selectable">{e.what}</h2>
        {e.why && <p className="dl-head__why selectable">{e.why}</p>}
        <dl className="dl-head__facts">
          <div>
            <dt>Expected by</dt>
            <dd>{sameLogin(e.expectedBy, me) ? `You (${e.expectedBy})` : e.expectedBy}</dd>
          </div>
          {e.setByAgent && (
            <div>
              <dt>Set by</dt>
              <dd title={setByAgentTitle(e, me)}>
                {setByAgentSource(e)}
                <span className="sr-only">. {setByAgentText(e, me)}.</span>
              </dd>
            </div>
          )}
          <div>
            <dt>Expected of</dt>
            <dd>{partyTextFor(e.expectedOf, me)}</dd>
          </div>
          <div>
            <dt>By</dt>
            <dd>
              {dayText(e.due)}
              {late && <span className="ex-late">, {late.charAt(0).toLowerCase() + late.slice(1)}</span>}
            </dd>
          </div>
          {e.firstDue !== e.due && (
            <div>
              <dt>First asked for</dt>
              <dd>{dayText(e.firstDue)}</dd>
            </div>
          )}
          {offered && (
            <div>
              <dt>Date offered</dt>
              <dd>{dayText(offered)}</dd>
            </div>
          )}
          {waits && (
            <div>
              <dt>Answer</dt>
              <dd>{waits}</dd>
            </div>
          )}
          {e.project && (
            <div>
              <dt>Project</dt>
              <dd>{e.project}</dd>
            </div>
          )}
          {e.parent && (
            <div>
              <dt>Serves</dt>
              <dd>
                <button type="button" className="dl-textlink" onClick={() => onOpenExpectation(e.parent as string)}>
                  <span className="mono">{e.parent}</span>
                  {parent && <span> {parent.expectation.what}</span>}
                </button>
              </dd>
            </div>
          )}
        </dl>
      </header>

      {notice && (
        <div className="dl-notice" role="status">
          <span>{notice}</span>
          <button type="button" className="btn ghost" onClick={() => dismissNotice(e.id)}>
            OK
          </button>
        </div>
      )}

      {e.about.length > 0 && <AboutPanel about={e.about} onOpenDecision={onOpenDecision} />}

      <YourMove view={view} />

      <TaskAgent view={view} />

      <Exchange expectation={e} now={now} />

      <SubExpectations
        view={view}
        subs={subs}
        me={me}
        onOpen={onOpenExpectation}
        onAdd={canAddSub ? () => setDialog({ kind: "newExpectation", parent: view }) : undefined}
      />

      {traced && <Why trace={trace} missing={traceMissing} me={me} now={now} onOpenExpectation={onOpenExpectation} onOpenDecision={onOpenDecision} />}
    </div>
  );
}

/** The epics, issues, pull requests and decisions a record names, as links. A question shows what waits on it the same way. */
export function AboutPanel({
  about,
  onOpenDecision,
  title = "What it is about",
}: {
  about: About[];
  onOpenDecision(id: string): void;
  title?: string;
}) {
  const titleId = useId();
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        {title}
      </h3>
      <ul className="ex-plain">
        {about.map((a, i) => {
          const url = aboutUrl(a);
          return (
            <li key={i}>
              {a.kind === "decision" ? (
                <span>
                  Decision{" "}
                  <button type="button" className="dl-textlink mono" onClick={() => onOpenDecision(a.decision)}>
                    {a.decision}
                  </button>
                </span>
              ) : (
                <span>
                  {ABOUT_KIND_LABEL[a.kind]}{" "}
                  <ExternalLink href={url ?? ""}>
                    <span className="mono">
                      {a.repo}#{a.number}
                    </span>
                  </ExternalLink>
                </span>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function Exchange({ expectation, now }: { expectation: Expectation; now: number }) {
  const titleId = useId();
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        The exchange
      </h3>
      <ol className="ex-exchange">
        {expectation.exchange.map((step, i) => {
          const agent = stepAgent(expectation, i);
          const title = agent ? stepAgentTitle(step, agent) : undefined;
          return (
            <li key={i} className="ex-exchange__step">
              <span className="ex-exchange__text selectable" title={title}>{stepSentence(step, i === 0, agent)}</span>{" "}
              {title && <span className="sr-only">{title}</span>}
              <span className="dim ex-exchange__when" title={exactLocal(step.at) ?? undefined}>
                {relativeAgo(step.at, now)}
              </span>
            </li>
          );
        })}
      </ol>
    </section>
  );
}

function SubExpectations({
  view,
  subs,
  me,
  onOpen,
  onAdd,
}: {
  view: ExpectationView;
  subs: ExpectationView[] | undefined;
  me: string | null;
  onOpen(id: string): void;
  onAdd?: () => void;
}) {
  const titleId = useId();
  const count = view.subExpectations.length;
  if (count === 0 && !onAdd) return null;
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Sub-expectations
      </h3>
      {count === 0 ? (
        <p className="dim ex-none">None yet. Add one when you need a part of this from someone else.</p>
      ) : subs && subs.length > 0 ? (
        <div className="ex-subs">
          {subs.map((sub) => (
            <ExpectationRow key={sub.expectation.id} view={sub} me={me} onOpen={onOpen} />
          ))}
        </div>
      ) : (
        // Their rows have not arrived: the ids are known from the view.
        <ul className="ex-plain">
          {view.subExpectations.map((sub) => (
            <li key={sub}>
              <button type="button" className="dl-textlink mono" onClick={() => onOpen(sub)}>
                {sub}
              </button>
            </li>
          ))}
        </ul>
      )}
      {onAdd && (
        <button type="button" className="btn ex-add" onClick={onAdd}>
          Add a sub-expectation
        </button>
      )}
    </section>
  );
}

function CauseLink({ cause, onOpenExpectation, onOpenDecision }: { cause: Cause; onOpenExpectation(id: string): void; onOpenDecision(id: string): void }) {
  return cause.kind === "expectation" ? (
    <span>
      sub-expectation{" "}
      <button type="button" className="dl-textlink mono" onClick={() => onOpenExpectation(cause.expectation)}>
        {cause.expectation}
      </button>
    </span>
  ) : (
    <span>
      decision{" "}
      <button type="button" className="dl-textlink mono" onClick={() => onOpenDecision(cause.decision)}>
        {cause.decision}
      </button>
    </span>
  );
}

function Why({
  trace,
  missing,
  me,
  now,
  onOpenExpectation,
  onOpenDecision,
}: {
  trace: Trace | undefined;
  /** Why the trace could not be read, when it could not. */
  missing: string | undefined;
  me: string | null;
  now: number;
  onOpenExpectation(id: string): void;
  onOpenDecision(id: string): void;
}) {
  const titleId = useId();
  return (
    <section className="dl-section ex-why" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Why
      </h3>
      {!trace ? (
        <p className="dim ex-none" role="status">
          {missing ?? "Loading the trace…"}
        </p>
      ) : (
        <>
          <ol className="ex-trace">
            {trace.steps.map((step) => (
              <TraceLine
                key={step.expectation}
                step={step}
                first={trace.causes.includes(step.expectation)}
                me={me}
                now={now}
                onOpenExpectation={onOpenExpectation}
                onOpenDecision={onOpenDecision}
              />
            ))}
          </ol>
          {trace.decisions.length > 0 && (
            <p className="ex-trace__decisions">
              {trace.decisions.length === 1 ? "A decision was named as a cause: " : "Decisions were named as a cause: "}
              {trace.decisions.map((d, i) => (
                <span key={d}>
                  {i > 0 && ", "}
                  <button type="button" className="dl-textlink mono" onClick={() => onOpenDecision(d)}>
                    {d}
                  </button>
                </span>
              ))}
              .
            </p>
          )}
          {trace.truncated && <p className="dim ex-none">The chain goes deeper than this shows.</p>}
        </>
      )}
    </section>
  );
}

function TraceLine({
  step,
  first,
  me,
  now,
  onOpenExpectation,
  onOpenDecision,
}: {
  step: TraceStep;
  first: boolean;
  me: string | null;
  now: number;
  onOpenExpectation(id: string): void;
  onOpenDecision(id: string): void;
}) {
  const late = lateText(step);
  return (
    <li className={first ? "ex-trace__step first" : "ex-trace__step"} style={{ marginLeft: `calc(${step.depth} * var(--ex-trace-step))` }} data-ex-trace={step.expectation} data-ex-depth={step.depth}>
      <div className="ex-trace__head">
        {step.depth > 0 && (
          <span className="ex-trace__arrow" aria-hidden="true">
            ↳
          </span>
        )}
        {step.depth === 0 ? (
          <span className="mono ex-trace__id">{step.expectation}</span>
        ) : (
          <button type="button" className="dl-textlink mono ex-trace__id" onClick={() => onOpenExpectation(step.expectation)}>
            {step.expectation}
          </button>
        )}
        <StandingPill standing={step.standing} />
        {first && <span className="dl-tag ex-trace__first">It slipped first here</span>}
        {step.named && <span className="dl-tag">Named as the cause</span>}
      </div>
      <p className="ex-trace__what selectable">{step.what}</p>
      <p className="ex-trace__facts dim">
        {betweenText(step, me)} · By {dayText(step.due)}
        {step.firstDue !== step.due && ` · First asked for ${dayText(step.firstDue)}`}
        {late && ` · ${late}`}
      </p>
      {step.troubles.length > 0 && (
        <ul className="ex-trace__troubles">
          {step.troubles.map((trouble) => (
            <li key={trouble}>{TROUBLE_LABEL[trouble]}</li>
          ))}
        </ul>
      )}
      {step.explanations.map((said, i) => (
        <p key={i} className="ex-trace__said">
          <span className="ex-trace__who">{said.by}{said.setByAgent && ", through an agent"}</span> <span className="dim" title={exactLocal(said.at) ?? undefined}>{relativeAgo(said.at, now)}</span>
          {": "}
          <span className="selectable">{said.note}</span>
          {said.because && (
            <span className="dim">
              {" "}
              It waited on <CauseLink cause={said.because} onOpenExpectation={onOpenExpectation} onOpenDecision={onOpenDecision} />.
            </span>
          )}
        </p>
      ))}
    </li>
  );
}
