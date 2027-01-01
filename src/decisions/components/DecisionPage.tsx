// One decision: the question and the plain explanation; notices (it changed
// while open, a grading was asked for, the grading may be out of date); why
// an agent closed it, when one did; the
// picks side by side; the
// answer and what it runs; the options; the grader's reasoning; what it
// blocks and waits on; history with a comment box. The actions the viewer may
// take sit in a bar: on a desktop under the heading, on a phone pinned to
// the bottom of the full screen.
//
// Who may do what is read from the view (its next statuses) and from who the
// viewer is; the backend checks again and its refusal is shown as it says it.

import { useEffect, useRef, useState } from "react";
import { useDecisions } from "../state/store";
import type { DecisionView, Visibility } from "../types";
import {
  LEVEL_LABEL,
  LOCAL_LABEL,
  RESTRICTED_LABEL,
  answerText,
  ageText,
  canAskForGrading,
  closedByAgentSource,
  closedByAgentText,
  recordedByAgentSource,
  recordedByAgentText,
  dueText,
  gradingAskedBy,
  isOpen,
  isLocal,
  isRestricted,
  letterOf,
  sameLogin,
  staleText,
  TRUSTED_GRADING_LABEL,
  movedByAgentSource,
  movedByAgentText,
} from "../lib/text";
import { exactLocal, relativeAgo } from "../../lib/format";
import { focusIsBusy, isDialogActive } from "../../lib/keys";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { Menu, MenuItem } from "../../components/ui/Menu";
import { ClosedByAgentTag, IrreversibleMark, LevelPill, LocalTag, RestrictedTag, StatusPill } from "./Marks";
import { OptionCard } from "./OptionCard";
import { GradingDetails, Picks } from "./Grading";
import { LinksPanel } from "./LinksPanel";
import { ActionsPanel } from "./ActionsPanel";
import { History } from "./History";
import { Questions } from "./Questions";
import { DecideSheet, type DecideStart } from "./DecideSheet";
import { PhoneScreen } from "./PhoneScreen";
import { InvolveDialog, TogetherBarButton, TogetherPanel } from "./TogetherPanel";
import { howDecided, partiesOf } from "../lib/togetherText";
import {
  AddLinkDialog,
  AddOptionDialog,
  DeferDialog,
  HandDialog,
  ChangeTypeDialog,
  NotADecisionDialog,
  ReplaceDialog,
  WithdrawDialog,
  type PageDialog,
} from "./ActionDialogs";
import "./DecisionPage.css";

interface DecisionPageProps {
  id: string;
  /** Where Back goes, in words: "Needs me". */
  backLabel: string;
  onBack(): void;
  onOpenDecision(id: string): void;
}

export function DecisionPage({ id, backLabel, onBack, onOpenDecision }: DecisionPageProps) {
  const isPhone = useIsPhone();
  const load = useDecisions((s) => s.load);
  const view = useDecisions(
    (s) => s.views[id] ?? s.needsMe.find((v) => v.decision.id === id) ?? s.open.find((v) => v.decision.id === id),
  );
  const missing = useDecisions((s) => s.missing[id]);

  useEffect(() => {
    void load(id);
  }, [id, load]);

  // Esc goes back, as it closes an open pull request, unless a dialog or a field has the keys.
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
    <DecisionBody view={view} onOpenDecision={onOpenDecision} isPhone={isPhone} />
  ) : (
    <p className="dl-page__wait" role="status">
      {missing ?? "Loading the decision…"}
    </p>
  );

  if (isPhone) {
    return (
      <PhoneScreen title={view ? view.decision.id : id} backLabel="Back" onBack={onBack}>
        {body}
      </PhoneScreen>
    );
  }
  return (
    <article className="dl-page" aria-label={`Decision ${id}`}>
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

/** Where a replaced or moved decision went. An old number in a pull request or a note leads on from here. */
function ReplacedBy({ id, onOpen }: { id: string; onOpen(id: string): void }) {
  return (
    <div className="dl-notice">
      <span>{id} took its place.</span>
      <button type="button" className="btn" onClick={() => onOpen(id)}>
        Open {id}
      </button>
    </div>
  );
}

function DecisionBody({ view, onOpenDecision, isPhone }: { view: DecisionView; onOpenDecision(id: string): void; isPhone: boolean }) {
  const d = view.decision;
  const me = useDecisions((s) => s.me?.login ?? null);
  const features = useDecisions((s) => s.features);
  const notice = useDecisions((s) => s.notices[d.id]);
  const dismissNotice = useDecisions((s) => s.dismissNotice);
  const actions = useDecisions((s) => s.actions[d.id]);
  const history = useDecisions((s) => s.history[d.id]);
  const regrade = useDecisions((s) => s.regrade);
  const cancelGrading = useDecisions((s) => s.cancelGrading);
  const resume = useDecisions((s) => s.resume);
  const now = useNow();
  const [decide, setDecide] = useState<DecideStart | null>(null);
  const [dialog, setDialog] = useState<PageDialog | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const moreRef = useRef<HTMLButtonElement>(null);

  const isDecider = sameLogin(d.decider, me);
  const isOwner = isDecider || sameLogin(d.filedBy.login, me);
  const next = view.nextStatuses;
  const open = isOpen(d.status);
  const local = isLocal(d);
  const restricted = isRestricted(d);
  // With colleagues involved nobody answers it alone: each chooses in "Deciding together".
  const isParty = partiesOf(d).some((who) => sameLogin(who, me));
  const canDecide = isDecider && next.includes("decided") && !d.together;
  const canInvolve = isDecider && !local && d.status.state === "needsYou";
  const grading = d.grading;
  // A decision is graded only when someone asks. While a grading asked for
  // has not arrived, the page says so instead of offering another.
  // Its job is for the computers of whoever asked. Asking moves a job that
  // waits for someone else's computer to the viewer's own.
  const askedBy = canAskForGrading(d.status) ? gradingAskedBy(history) : null;
  const askedFor = askedBy !== null;
  const askedByMe = sameLogin(askedBy, me);
  const canGrade = canAskForGrading(d.status) && !askedFor;
  const gradeLabel = grading ? "Grade again" : "Grade";
  const due = dueText(d.dueAt, now);
  const agent = d.closedByAgent ?? null;
  const closedText = closedByAgentText(d, me);
  const movedText = movedByAgentText(d, me);

  const act = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setMessage(null);
    try {
      await fn();
    } catch (e) {
      setMessage(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const more: { key: string; label: string; run(): void; danger?: boolean }[] = [];
  if (open) more.push({ key: "addOption", label: "Add an option…", run: () => setDialog("addOption") });
  if (isOwner && next.length > 0) more.push({ key: "addLink", label: "Add a link…", run: () => setDialog("addLink") });
  if (canInvolve && (isPhone || d.together)) more.push({ key: "involve", label: d.together ? "Involve another colleague…" : "Involve colleague…", run: () => setDialog("involve") });
  if (isDecider && open && !d.together) more.push({ key: "hand", label: "Hand to a teammate…", run: () => setDialog("hand") });
  if (isDecider && next.includes("replaced")) more.push({ key: "replace", label: "Replace…", run: () => setDialog("replace") });
  if (isDecider && next.includes("notADecision")) more.push({ key: "notADecision", label: "Not a decision…", run: () => setDialog("notADecision") });
  // Between the team and its readers in any status: one that was answered can still hold something not everyone should
  // read. To or from this computer it is moved, which needs a computer that keeps decisions, and an open decision.
  const canMove = features.local && !isPhone && open && !d.together;
  const types: Visibility[] = local ? (canMove ? ["team", "restricted", "local"] : []) : canMove ? ["team", "restricted", "local"] : ["team", "restricted"];
  // On a local one it is a button of its own: how a decision leaves this Mac should not have to be looked for.
  const offerMove = isDecider && local && types.length > 0;
  if (isDecider && types.length > 0 && !offerMove) more.push({ key: "changeType", label: "Change who can read it…", run: () => setDialog("changeType") });
  if (isOwner && next.includes("withdrawn")) more.push({ key: "withdraw", label: "Withdraw…", run: () => setDialog("withdraw"), danger: true });

  const firstPick = grading?.report.pick.option ?? d.authorPick?.option ?? d.options[0]?.id;
  const firstChoice: DecideStart = firstPick ? { kind: "option", option: firstPick } : { kind: "other" };

  const bar = (
    <div className="dl-bar" role="group" aria-label="Actions">
      {canDecide && isPhone && (
        <button type="button" className="btn primary" onClick={() => setDecide(firstChoice)}>
          Decide
        </button>
      )}
      {isPhone && <TogetherBarButton view={view} />}
      {canDecide && (
        <button type="button" className="btn" onClick={() => setDecide({ kind: "other" })}>
          Give another answer
        </button>
      )}
      {canInvolve && !d.together && !isPhone && (
        <button type="button" className="btn" onClick={() => setDialog("involve")}>
          Involve colleague…
        </button>
      )}
      {canGrade && (
        <button type="button" className="btn" disabled={busy} onClick={() => void act(() => regrade(d.id, null))}>
          {gradeLabel}
        </button>
      )}
      {isDecider && next.includes("deferred") && d.status.state !== "deferred" && (
        <button type="button" className="btn" onClick={() => setDialog("defer")}>
          Defer…
        </button>
      )}
      {isParty && d.status.state === "deferred" && (
        <button type="button" className="btn" disabled={busy} onClick={() => void act(() => resume(d.id, d.version))}>
          Bring it back
        </button>
      )}
      {offerMove && (
        <button type="button" className="btn" onClick={() => setDialog("changeType")}>
          Change who can read it…
        </button>
      )}
      {more.length > 0 && (
        <button
          ref={moreRef}
          type="button"
          className="btn"
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={() => setMenuOpen((o) => !o)}
        >
          More…
        </button>
      )}
      {menuOpen && (
        <Menu
          anchor={moreRef}
          label="More actions"
          align="start"
          onClose={(refocus) => {
            setMenuOpen(false);
            if (refocus) moreRef.current?.focus();
          }}
        >
          {more.map((item) => (
            <MenuItem
              key={item.key}
              danger={item.danger}
              onSelect={() => {
                setMenuOpen(false);
                moreRef.current?.focus();
                item.run();
              }}
            >
              {item.label}
            </MenuItem>
          ))}
        </Menu>
      )}
      {message && (
        <span className="dl-bar__msg" role="alert">
          {message}
        </span>
      )}
    </div>
  );
  const showBar = canDecide || canGrade || more.length > 0 || (isDecider && next.includes("deferred")) || (isParty && d.status.state === "deferred");

  return (
    <div className="dl-body">
      <header className="dl-head">
        <div className="dl-head__marks">
          <span className="mono dl-head__id selectable">{d.id}</span>
          <StatusPill status={d.status} />
          {open && <LevelPill level={view.level} overridden={d.importance.overridden != null} />}
          {open && d.importance.overridden && <span className="dl-head__rules dim">The rules say {LEVEL_LABEL[view.computedLevel]}</span>}
          {d.cannotBeUndone && <IrreversibleMark />}
          {d.gradingDepth !== "full" && <span className="dl-head__depth dim">Grading: {d.gradingDepth}</span>}
          {local && <LocalTag />}
          {restricted && <RestrictedTag />}
          {closedText && <ClosedByAgentTag title={closedText} />}
        </div>
        <h2 className="dl-head__question selectable">{d.question}</h2>
        <p className="dl-head__why selectable">{d.whyItMatters}</p>
        <dl className="dl-head__facts">
          <div>
            <dt>Decider</dt>
            <dd>{isDecider ? `You (${d.decider})` : d.decider}</dd>
          </div>
          <div>
            <dt>Filed</dt>
            <dd title={exactLocal(d.createdAt) ?? undefined}>
              {ageText(d.createdAt, now).replace(/^Filed /, "")} by {d.filedBy.login}
              {d.filedBy.thread && (
                <>
                  {" "}
                  through thread <span className="mono selectable">{d.filedBy.thread}</span>
                </>
              )}
            </dd>
          </div>
          {movedText && d.movedByAgent && (
            <div>
              <dt>Moved</dt>
              <dd className="selectable">
                {movedText}
                {movedByAgentSource(d.movedByAgent)}
              </dd>
            </div>
          )}
          {(d.project || d.area) && (
            <div>
              <dt>Project</dt>
              <dd>{[d.project, d.area].filter(Boolean).join(" · ")}</dd>
            </div>
          )}
          {due && (
            <div>
              <dt>Due</dt>
              <dd title={exactLocal(d.dueAt) ?? undefined}>{due}</dd>
            </div>
          )}
          <div>
            <dt>What answering frees</dt>
            <dd>{view.freesText.replace(/^Frees: /, "")}</dd>
          </div>
        </dl>
        {local && (
          <p className="dl-head__local dim">
            {LOCAL_LABEL}: kept and graded on this computer, never sent to the team's service, and never commented on GitHub.
          </p>
        )}
        {restricted && (
          <p className="dl-head__local dim">
            {RESTRICTED_LABEL}: only DCG team members, its decider, whoever filed it and any colleague involved can read it. It is never commented on
            GitHub and does not show in the roadmap.
          </p>
        )}
      </header>

      {showBar && !isPhone && bar}

      {d.status.state === "replaced" && <ReplacedBy id={d.status.by} onOpen={onOpenDecision} />}

      {notice && (
        <div className="dl-notice" role="status">
          <span>{notice}</span>
          <button type="button" className="btn ghost" onClick={() => dismissNotice(d.id)}>
            OK
          </button>
        </div>
      )}

      {agent && (
        <section className="dl-section dl-outcome" aria-labelledby="dl-closed-title">
          <h3 className="dl-section__title" id="dl-closed-title">
            Why it was closed
          </h3>
          <p className="dl-outcome__answer selectable">{agent.reason}</p>
          <p className="dl-outcome__by dim selectable">
            {closedText}
            {closedByAgentSource(agent)} · <span title={exactLocal(d.updatedAt) ?? undefined}>{relativeAgo(d.updatedAt, now)}</span>
          </p>
        </section>
      )}

      {askedFor && (
        <div className="dl-asked">
          <p className="dl-asked__text" role="status">
            Grading asked for. It runs on a computer of {askedByMe ? "yours" : askedBy} that carries out decisions, and shows here when it
            arrives. The decision can be answered without waiting.{" "}
            {askedByMe
              ? "If it failed, asking again starts it over."
              : "Unless that computer is grading it now, you can have yours grade it instead."}
          </p>
          <div className="dl-asked__actions">
            {/* Whoever asked and the decider can take the ask back while it
                waits; the register refuses one that is being graded now. */}
            {(askedByMe || isDecider) && (
              <button type="button" className="btn ghost" disabled={busy} onClick={() => void act(() => cancelGrading(d.id, null))}>
                Cancel the grading
              </button>
            )}
            <button
              type="button"
              className="btn ghost"
              disabled={busy}
              onClick={() => void act(() => regrade(d.id, askedByMe ? "Asked again." : "Asked for it to run on my computer."))}
            >
              {askedByMe ? "Ask again" : "Grade on my computer"}
            </button>
          </div>
        </div>
      )}

      {view.stale.length > 0 && (
        <section className="dl-stale" aria-labelledby="dl-stale-title">
          <h3 id="dl-stale-title" className="dl-stale__title">
            <span aria-hidden="true">⚠ </span>May be out of date
          </h3>
          <ul>
            {view.stale.map((reason, i) => (
              <li key={i}>{staleText(reason)}</li>
            ))}
          </ul>
          {canGrade && (
            <button type="button" className="btn" disabled={busy} onClick={() => void act(() => regrade(d.id, "The grading may be out of date."))}>
              Grade again
            </button>
          )}
        </section>
      )}

      <Picks view={view} />

      <TogetherPanel view={view} now={now} />

      {d.outcome && (
        <section className="dl-section dl-outcome" aria-labelledby="dl-outcome-title">
          <h3 className="dl-section__title" id="dl-outcome-title">
            The answer
          </h3>
          <p className="dl-outcome__answer selectable">{answerText(d.outcome.answer, d)}</p>
          {howDecided(d, me) && <p className="dl-outcome__note">{howDecided(d, me)}</p>}
          {d.outcome.trustedGrading && <p className="dl-outcome__trust">{TRUSTED_GRADING_LABEL}</p>}
          <p className="dl-outcome__by dim">
            {d.together ? "Made final by" : "By"} {d.outcome.decidedBy},{" "}
            <span title={exactLocal(d.outcome.decidedAt) ?? undefined}>{relativeAgo(d.outcome.decidedAt, now)}</span>
          </p>
          {d.outcome.note && <p className="dl-outcome__note selectable">{d.outcome.note}</p>}
          {d.outcome.recordedByAgent && (
            <p className="dl-outcome__by dim">
              {recordedByAgentText(d, me)}
              {recordedByAgentSource(d.outcome.recordedByAgent)}, from what {isDecider ? "you" : d.decider} wrote:{" "}
              <span className="selectable">"{d.outcome.recordedByAgent.personSaid}"</span>
            </p>
          )}
        </section>
      )}

      {actions && actions.length > 0 && <ActionsPanel id={d.id} version={d.version} actions={actions} canConfirm={isParty} />}

      <section className="dl-section" aria-labelledby="dl-options-title">
        <h3 className="dl-section__title" id="dl-options-title">
          Options
        </h3>
        <div className="dl-options">
          {d.options.map((o) => (
            <OptionCard
              key={o.id}
              option={o}
              grade={grading?.report.grades.find((g) => g.option === o.id)}
              letter={letterOf(view, o.id)}
              graderPick={grading?.report.pick.option === o.id}
              authorPick={d.authorPick?.option === o.id}
              chosen={d.outcome?.answer.kind === "option" && d.outcome.answer.option === o.id}
              onChoose={canDecide ? () => setDecide({ kind: "option", option: o.id }) : undefined}
            />
          ))}
        </div>
      </section>

      <Questions view={view} entries={history ?? []} now={now} canAsk={features.followUp && !isPhone && open} />
      <GradingDetails view={view} now={now} onOpenDecision={onOpenDecision} />
      <LinksPanel decision={d} onOpenDecision={onOpenDecision} canEdit={isOwner && next.length > 0} />
      <History id={d.id} entries={history ?? []} now={now} canComment={!d.status.state.match(/^(withdrawn|replaced|notADecision)$/)} />

      {showBar && isPhone && bar}

      {decide && <DecideSheet view={view} start={decide} onClose={() => setDecide(null)} />}
      {dialog === "defer" && <DeferDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "involve" && <InvolveDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "hand" && <HandDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "withdraw" && <WithdrawDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "notADecision" && <NotADecisionDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "replace" && <ReplaceDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "changeType" && <ChangeTypeDialog view={view} types={types} onClose={() => setDialog(null)} onChanged={onOpenDecision} />}
      {dialog === "addOption" && <AddOptionDialog view={view} onClose={() => setDialog(null)} />}
      {dialog === "addLink" && <AddLinkDialog view={view} onClose={() => setDialog(null)} />}
    </div>
  );
}
