// "What's left?" about an epic or a category: the button that asks, where
// the latest run stands while it waits or runs ("Waiting for sam's
// computer…", "Running on Sam's Mac Studio since 14:02…", with Stop for the
// person who asked), the sentence a failed run ended with, and the latest
// answer: its summary, then "Done", "Left" and "Not on the list", each line
// with what it is about. An issue or a pull request opens on GitHub; a
// decision, a question or an expectation opens its page in the app.
//
// On an epic's page it is a section of its own (`WhatsLeft`). On the
// Roadmap, each category's heading has one button (`CategoryWhatsLeft`):
// "What's left?" opens the category's answer in a dialog (a sheet on a phone),
// which asks as it opens when nothing was asked yet; once there is a run, the
// button only opens it.
//
// A run is its asker's: their own run that waits or runs shows with Stop, and
// another person's shows where it stands with a button to ask one's own.
//
// The UI decides nothing here: which run is the latest, whether it waits,
// and what an answer says are the backend's. Every text is plain text, never
// markup. A chunk of its own (`WhatsLeftLazy.tsx`), which keeps the web
// page's main chunk under 500 kB.

import { useEffect, useId, useRef, useState } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { exactLocal } from "../../lib/format";
import { useNow } from "../../lib/useNow";
import { runScopeKey, useDecisions } from "../state/store";
import type { AnswerLine, AnswerRef, LeftLine, RoadmapRunView, RunScope, WhatsLeftAnswer } from "../types";
import { useOpenDecision, useOpenEpic, useOpenExpectation, useOpenQuestion } from "../useNav";
import {
  ASK_AGAIN,
  ASK_WHATS_LEFT,
  NEXT_ACTION_LABEL,
  RUN_STATE_LABEL,
  WHATS_LEFT_NEEDS_SERVICE,
  answeredLine,
  refLabel,
  refText,
  refUrl,
  runStatusLine,
} from "../lib/whatsLeftText";
import { ExternalLink } from "./PrLine";
import "./WhatsLeft.css";

export interface WhatsLeftProps {
  scope: RunScope;
  /** True for an epic that is done or dropped: nothing can be asked about it. */
  closed?: boolean;
  /** Asks once as it opens, and shows the refusal when there is one (a category's heading). */
  askOnOpen?: boolean;
}

/** The answer of the latest run, or of the run that answered last. */
function answerOf(latest: RoadmapRunView | undefined, answered: RoadmapRunView | null | undefined): { run: RoadmapRunView; answer: WhatsLeftAnswer } | null {
  for (const run of [latest, answered]) {
    if (run?.state.state === "done") return { run, answer: run.state.answer };
  }
  return null;
}

/** Reads the runs of `scope` as it shows, and again when a run changes. */
function useRuns(scope: RunScope) {
  const key = runScopeKey(scope);
  const state = useDecisions((s) => s.roadmapRuns[key]);
  const load = useDecisions((s) => s.loadRoadmapRuns);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  const scopeKind = scope.kind;
  const scopeId = scope.kind === "epic" ? scope.epic : scope.category;
  useEffect(() => {
    void load(scopeKind === "epic" ? { kind: "epic", epic: scopeId } : { kind: "category", category: scopeId });
  }, [load, scopeKind, scopeId, changes]);
  return state;
}

/** Everything about the runs of one scope: the button, where the latest stands, and the latest answer. */
export function WhatsLeftBody({ scope, closed = false, askOnOpen = false }: WhatsLeftProps) {
  const state = useRuns(scope);
  const ask = useDecisions((s) => s.askWhatsLeft);
  const stop = useDecisions((s) => s.stopRoadmapRun);
  const me = useDecisions((s) => s.me?.login ?? null);
  const now = useNow();
  const [busy, setBusy] = useState(askOnOpen);
  const [error, setError] = useState<string | null>(null);
  const asked = useRef(false);
  useEffect(() => {
    if (!askOnOpen || asked.current) return;
    asked.current = true;
    ask(scope)
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => setBusy(false));
  }, [askOnOpen, ask, scope]);

  if (state?.unavailable) {
    return (
      <p className="dim wl-none" role="status">
        {WHATS_LEFT_NEEDS_SERVICE}
      </p>
    );
  }
  const latest = state?.runs?.latest;
  const found = answerOf(latest, state?.runs?.answer);
  const mine = latest != null && me != null && latest.askedBy.toLowerCase() === me.toLowerCase();
  // Another person's run that waits or runs is theirs: the viewer may ask their own.
  const open = mine && (latest?.state.state === "asked" || latest?.state.state === "running");

  const act = async (step: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await step();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="wl-body">
      {!state?.loaded && !latest && (
        <p className="dim wl-none" role="status">
          Reading what was last asked…
        </p>
      )}
      {state?.error && (
        <p className="dim wl-none" role="status">
          {state.error}
        </p>
      )}
      {latest && latest.state.state !== "done" && (
        <div className="wl-status" role="status">
          <span className={`pill wl-state ${latest.state.state}`}>{RUN_STATE_LABEL[latest.state.state]}</span>
          <span className="wl-status__text selectable">{runStatusLine(latest, now)}</span>
          {open && (
            <button type="button" className="btn ghost wl-stop" disabled={busy} onClick={() => void act(() => stop(scope, latest.id))}>
              Stop
            </button>
          )}
        </div>
      )}
      {!open && !closed && state?.loaded && (
        <div className="wl-bar">
          <button type="button" className="btn" disabled={busy} onClick={() => void act(() => ask(scope))}>
            {busy ? "Asking…" : latest ? ASK_AGAIN : ASK_WHATS_LEFT}
          </button>
          {(!latest || !mine) && <span className="dim wl-hint">A computer of yours that answers “What's left?” reads the code and GitHub, and the answer shows here.</span>}
        </div>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
      {found && <Answer run={found.run} answer={found.answer} now={now} older={found.run !== latest} />}
    </div>
  );
}

/** "What's left" on an epic's page: a section of its own. */
export function WhatsLeft(props: WhatsLeftProps) {
  const titleId = useId();
  return (
    <section className="dl-section wl" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        What's left
      </h3>
      <WhatsLeftBody {...props} />
    </section>
  );
}

/** The one button on a category's heading. Before anything was asked it asks, and opens the answer's dialog either way. */
export function CategoryWhatsLeft({ category, title }: { category: string; title: string }) {
  const scope: RunScope = { kind: "category", category };
  const state = useDecisions((s) => s.roadmapRuns[runScopeKey(scope)]);
  const loadAll = useDecisions((s) => s.loadCategoryRuns);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  const [showing, setShowing] = useState(false);
  useEffect(() => {
    void loadAll();
  }, [loadAll, changes]);
  const latest = state?.runs?.latest;
  const asked = latest != null;
  const label = asked ? "What's left" : ASK_WHATS_LEFT;
  const [askOnOpen, setAskOnOpen] = useState(false);
  const onClick = () => {
    // Nothing asked yet: the dialog asks as it opens, and shows the refusal if there is one.
    setAskOnOpen(!asked);
    setShowing(true);
  };
  return (
    <>
      <button
        type="button"
        className="btn ghost rm-cat__action wl-open"
        aria-haspopup="dialog"
        aria-label={`${label} in the category ${title}${latest ? `, ${RUN_STATE_LABEL[latest.state.state].toLowerCase()}` : ""}`}
        onClick={onClick}
      >
        {label}
        {latest && latest.state.state !== "done" && <span className="wl-open__state"> · {RUN_STATE_LABEL[latest.state.state]}</span>}
      </button>
      {showing && (
        <Dialog title={`What's left in ${title}`} description="What a computer found done and left in the category's open epics, and work that is not listed." onClose={() => setShowing(false)}>
          <div className="dialog-body">
            <WhatsLeftBody scope={scope} askOnOpen={askOnOpen} />
          </div>
          <div className="dialog-actions">
            <button type="button" className="btn" onClick={() => setShowing(false)}>
              Close
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}

function Answer({ run, answer, now, older }: { run: RoadmapRunView; answer: WhatsLeftAnswer; now: number; older: boolean }) {
  return (
    <div className="wl-answer">
      {older && <p className="dim wl-older">The last answer:</p>}
      {answer.summary.split("\n").filter((line) => line.trim()).map((line, index) => (
        <p key={index} className="wl-summary selectable">
          {line}
        </p>
      ))}
      <Lines title="Done" lines={answer.done} />
      <Lines title="Left" lines={answer.left} />
      <Lines title="Not on the list" lines={answer.notListed} />
      <p className="dim wl-meta" title={exactLocal(run.endedAt) ?? undefined}>
        {answeredLine(run, answer.commits, now)}
      </p>
    </div>
  );
}

function Lines({ title, lines }: { title: string; lines: (AnswerLine | LeftLine)[] }) {
  const titleId = useId();
  return (
    <div className="wl-part">
      <h4 className="wl-part__title" id={titleId}>
        {title} <span className="dim">({lines.length})</span>
      </h4>
      {lines.length === 0 ? (
        <p className="dim wl-none">Nothing.</p>
      ) : (
        <ul className="wl-lines" aria-labelledby={titleId}>
          {lines.map((line, index) => (
            <Line key={index} line={line} />
          ))}
        </ul>
      )}
    </div>
  );
}

function Line({ line }: { line: AnswerLine | LeftLine }) {
  const openEpic = useOpenEpic();
  const left = "next" in line ? line : null;
  return (
    <li className="wl-line">
      <div className="wl-line__head">
        {line.epic && (
          <button type="button" className="mono wl-epic" aria-label={`Epic ${line.epic}`} onClick={() => openEpic(line.epic!)}>
            {line.epic}
          </button>
        )}
        {left && <span className={`pill wl-next ${left.next}`}>{NEXT_ACTION_LABEL[left.next]}</span>}
        <span className="wl-line__text selectable">{line.text}</span>
      </div>
      {(line.refs.length > 0 || left?.waitsOn) && (
        <div className="wl-line__facts">
          {left?.waitsOn && <span className="dim">Waits on {left.waitsOn}</span>}
          {line.refs.map((ref) => (
            <Ref key={refText(ref)} reference={ref} />
          ))}
        </div>
      )}
    </li>
  );
}

function Ref({ reference }: { reference: AnswerRef }) {
  const openDecision = useOpenDecision();
  const openQuestion = useOpenQuestion();
  const openExpectation = useOpenExpectation();
  const url = refUrl(reference);
  if (url) {
    return (
      <ExternalLink href={url}>
        <span className="mono wl-ref" aria-label={refLabel(reference)}>
          {refText(reference)}
        </span>
      </ExternalLink>
    );
  }
  const open = () => {
    if (reference.kind === "decision") openDecision(reference.decision);
    else if (reference.kind === "question") openQuestion(reference.question);
    else if (reference.kind === "expectation") openExpectation(reference.expectation);
  };
  return (
    <button type="button" className="mono wl-ref wl-ref--app" aria-label={refLabel(reference)} onClick={open}>
      {refText(reference)}
    </button>
  );
}
