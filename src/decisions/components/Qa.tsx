// QA runs of the roadmap: "Start QA" on an epic's page, on each category's
// heading and on each goal's card, and "Test everything" (in the area the
// screen's drop-down shows) on the Roadmap and on Goals. Each opens the
// same confirmation (what it tests, on whose computer, with Opus 5.5, that it
// can take hours and costs model time, the branch and the parts as fields).
// While a run waits or runs, one status line says where it stands, with Stop
// for the person who asked. Then the latest result: what QA has shown of each
// epic ("12 of 14 passed (1 failed, 1 blocked) on a local network, 2 days
// ago, at platform abc1234", "No network came up, 2 days ago", "Never run",
// "No check covers this"), and a table of the checks of the latest run, each
// verdict in words, that can show only the failures. A goal's card has one
// line for its category ("QA on a local network: 9 of 15 epics covered, …"),
// from the one read of everything the Goals screen makes.
//
// The UI decides nothing here: which run is the latest, where it stands, the
// counts and which epic a check covers are the backend's (core's `QaCoverage`
// and `QaAnswer`). Every text is plain text, never markup. A chunk of its own
// (`QaLazy.tsx`), which keeps the web page's main chunk under 500 kB.

import { useEffect, useId, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { exactLocal } from "../../lib/format";
import { useNow } from "../../lib/useNow";
import { runScopeKey, useDecisions } from "../state/store";
import type { EpicId, QaAnswer, QaCheck, QaPart, RoadmapArea, RoadmapRunView, RunScope } from "../types";
import { useOpenEpic } from "../useNav";
import {
  CHECK_SOURCE_LABEL,
  PART_QA_LABEL,
  QA_BRANCH_HINT,
  QA_COST,
  QA_NEEDS_SERVICE,
  QA_PARTS,
  QA_PART_LABEL,
  START_QA,
  VERDICT_LABEL,
  epicQaLine,
  everythingWords,
  partQaText,
  qaAskLine,
  qaRunLine,
  qaScopeWords,
  qaWhat,
  testEverythingLabel,
  testEverythingTitle,
} from "../lib/qaText";
import { RUN_STATE_LABEL, runStatusLine } from "../lib/whatsLeftText";
import "./Qa.css";

export interface QaProps {
  scope: RunScope;
  /** The epic's or the category's title, or "Everything". */
  title: string;
  /** True for an epic that is done or dropped: QA is not asked of it. */
  closed?: boolean;
}

/** Core's branch rule, checked before sending so a typo gets one plain sentence. */
function branchProblem(branch: string): string | null {
  if (!branch) return null;
  const fine =
    /^[A-Za-z0-9][A-Za-z0-9._/-]{0,99}$/.test(branch) &&
    !branch.includes("..") &&
    !branch.includes("//") &&
    !branch.includes("/.") &&
    !branch.endsWith("/") &&
    !branch.endsWith(".") &&
    !branch.endsWith(".lock");
  return fine ? null : "That is not a branch name: letters, digits, “.”, “_”, “-” and “/”, such as v5.2-dev.";
}

/** Reads the QA runs and what QA has shown of `scope` as it shows, and again when a run changes. */
function useQa(scope: RunScope) {
  const key = runScopeKey(scope);
  const runs = useDecisions((s) => s.qaRuns[key]);
  const coverage = useDecisions((s) => s.qaCoverage[key]);
  const loadRuns = useDecisions((s) => s.loadQaRuns);
  const loadCoverage = useDecisions((s) => s.loadQaCoverage);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  useEffect(() => {
    void loadRuns(scope);
    void loadCoverage(scope);
    // The key names the scope in full.
  }, [loadRuns, loadCoverage, key, changes]);
  return { runs, coverage };
}

/** The answer of the latest run, or of the run that answered last. */
function answerOf(latest: RoadmapRunView | undefined, answered: RoadmapRunView | null | undefined): { run: RoadmapRunView; answer: QaAnswer } | null {
  for (const run of [latest, answered]) {
    if (run?.state.state === "done" && run.state.answer.kind === "qa") return { run, answer: run.state.answer };
  }
  return null;
}

/** Everything about QA of one scope: where the latest run stands, Start QA, and the latest result. */
export function QaBody({ scope, title, closed = false, startLabel = START_QA }: QaProps & { startLabel?: string }) {
  const { runs, coverage } = useQa(scope);
  const stop = useDecisions((s) => s.stopQaRun);
  const me = useDecisions((s) => s.me?.login ?? null);
  const now = useNow();
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (runs?.unavailable || coverage?.unavailable) {
    return (
      <p className="dim qa-none" role="status">
        {QA_NEEDS_SERVICE}
      </p>
    );
  }
  const latest = runs?.runs?.latest;
  const open = latest?.state.state === "asked" || latest?.state.state === "running";
  const mine = latest != null && me != null && latest.askedBy.toLowerCase() === me.toLowerCase();
  const found = answerOf(latest, runs?.runs?.answer);
  const onStop = async () => {
    if (busy || !latest) return;
    setBusy(true);
    setError(null);
    try {
      await stop(scope, latest.id);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="qa-body">
      {!runs?.loaded && !latest && (
        <p className="dim qa-none" role="status">
          Reading what QA has shown…
        </p>
      )}
      {(runs?.error || coverage?.error) && (
        <p className="dim qa-none" role="status">
          {runs?.error ?? coverage?.error}
        </p>
      )}
      {latest && latest.state.state !== "done" && (
        <div className="qa-status" role="status">
          <span className={`pill qa-state ${latest.state.state}`}>{RUN_STATE_LABEL[latest.state.state]}</span>
          <span className="qa-status__text selectable">
            {runStatusLine(latest, now)}
            {open && qaAskLine(latest) ? ` ${qaAskLine(latest)}` : ""}
          </span>
          {open && mine && (
            <button type="button" className="btn ghost qa-stop" disabled={busy} onClick={() => void onStop()}>
              Stop
            </button>
          )}
        </div>
      )}
      {!open && !closed && runs?.loaded && (
        <div className="qa-bar">
          <button type="button" className="btn" onClick={() => setAsking(true)}>
            {startLabel}
          </button>
          {!found && <span className="dim qa-hint">A computer of yours with “Run QA on this computer” on tests it on a local network, and the result shows here.</span>}
        </div>
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
      {scope.kind === "epic" ? (
        <EpicResult epic={scope.epic} />
      ) : (
        <ScopeResult scope={scope} found={found} older={found?.run !== latest} />
      )}
      {asking && <StartQaDialog scope={scope} title={title} suggested={coverage?.coverage?.branch ?? null} onClose={() => setAsking(false)} />}
    </div>
  );
}

/** What QA has shown of one epic, as one line. Reads it itself unless `load` is false (a list that read every epic at once). */
export function EpicQaLine({ epic, load = true }: { epic: EpicId; load?: boolean }) {
  const shown = useDecisions((s) => s.epicQa[epic]);
  const loadCoverage = useDecisions((s) => s.loadQaCoverage);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  const now = useNow();
  useEffect(() => {
    if (load) void loadCoverage({ kind: "epic", epic });
  }, [load, loadCoverage, epic, changes]);
  if (!shown) return null;
  const coverage = shown.coverage;
  return (
    <span className={`qa-line ${coverage.state}`} title={coverage.state === "neverRun" ? undefined : (exactLocal(coverage.endedAt) ?? undefined)}>
      <span className="qa-line__label">QA:</span> {epicQaLine(coverage, now)}
    </span>
  );
}

/** On an epic's page: its line, then the checks of the run that line names that cover it. */
function EpicResult({ epic }: { epic: EpicId }) {
  const shown = useDecisions((s) => s.epicQa[epic]);
  const runId = shown && shown.coverage.state !== "neverRun" ? shown.coverage.run : null;
  const run = useDecisions((s) => (runId ? s.qaRunViews[runId] : undefined));
  const loadRun = useDecisions((s) => s.loadQaRun);
  useEffect(() => {
    if (runId) void loadRun(runId);
  }, [loadRun, runId]);
  if (!shown) return null;
  const answer = run?.state.state === "done" && run.state.answer.kind === "qa" ? run.state.answer : null;
  return (
    <div className="qa-result">
      <p className="qa-result__line">
        <EpicQaLine epic={epic} load={false} />
      </p>
      {run && answer && run.scope.kind !== "epic" && (
        <p className="dim qa-meta">
          From the QA run of {qaScopeWords(run.scope, run.title)}, asked by {run.askedBy}.
        </p>
      )}
      {answer && <Checks checks={answer.checks.filter((check) => check.epics.includes(epic))} />}
    </div>
  );
}

/** For a category or everything: the run's own line and summary, each epic's line, and every check. */
function ScopeResult({ scope, found, older }: { scope: RunScope; found: { run: RoadmapRunView; answer: QaAnswer } | null; older: boolean }) {
  const coverage = useDecisions((s) => s.qaCoverage[runScopeKey(scope)]?.coverage);
  const openEpic = useOpenEpic();
  const now = useNow();
  const titleId = useId();
  return (
    <div className="qa-result">
      {found && (
        <>
          {older && <p className="dim qa-meta">The last result:</p>}
          <p className="qa-result__line" title={exactLocal(found.run.endedAt) ?? undefined}>
            {qaRunLine(found.run, found.answer, now)}
          </p>
          {found.answer.summary
            .split("\n")
            .filter((line) => line.trim())
            .map((line, index) => (
              <p key={index} className="qa-summary selectable">
                {line}
              </p>
            ))}
          {found.answer.networkProblems.length > 0 && (
            <div className="qa-part">
              <h4 className="qa-part__title">Bringing the network up</h4>
              <ul className="qa-problems">
                {found.answer.networkProblems.map((line, index) => (
                  <li key={index} className="selectable">
                    {line}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}
      {coverage && coverage.epics.length > 0 && (
        <div className="qa-part">
          <h4 className="qa-part__title" id={titleId}>
            By epic
          </h4>
          <ul className="qa-epics" aria-labelledby={titleId}>
            {coverage.epics.map((held) => (
              <li key={held.epic} className="qa-epic">
                <button type="button" className="mono qa-epic__id" aria-label={`Epic ${held.epic}`} onClick={() => openEpic(held.epic)}>
                  {held.epic}
                </button>
                <span className={`qa-line ${held.coverage.state}`}>{epicQaLine(held.coverage, now)}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {found && <Checks checks={found.answer.checks} />}
    </div>
  );
}

/** The checks of a run: id, title, source, verdict in words, note; can show only the failures. */
export function Checks({ checks }: { checks: QaCheck[] }) {
  const [onlyFailures, setOnlyFailures] = useState(false);
  const titleId = useId();
  const shown = onlyFailures ? checks.filter((check) => check.verdict === "fail") : checks;
  const failures = checks.filter((check) => check.verdict === "fail").length;
  return (
    <div className="qa-part">
      <div className="qa-checks__head">
        <h4 className="qa-part__title" id={titleId}>
          Checks <span className="dim">({checks.length})</span>
        </h4>
        <label className="dl-check qa-only">
          <input type="checkbox" checked={onlyFailures} onChange={(e) => setOnlyFailures(e.target.checked)} />
          <span>Only failures ({failures})</span>
        </label>
      </div>
      {shown.length === 0 ? (
        <p className="dim qa-none">{onlyFailures ? "No check failed." : "No check covers it."}</p>
      ) : (
        <table className="qa-checks" aria-labelledby={titleId}>
          <thead>
            <tr>
              <th scope="col">Check</th>
              <th scope="col">What it checks</th>
              <th scope="col">Source</th>
              <th scope="col">Verdict</th>
              <th scope="col">Note</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((check, index) => (
              <tr key={`${check.source}:${check.id}:${index}`} className={`qa-check ${check.verdict}`}>
                <td className="mono qa-check__id selectable" data-label="Check">
                  {check.id}
                </td>
                <td className="selectable" data-label="What it checks">
                  {check.title}
                </td>
                <td data-label="Source">{CHECK_SOURCE_LABEL[check.source]}</td>
                <td data-label="Verdict">
                  <span className={`pill qa-verdict ${check.verdict}`}>{VERDICT_LABEL[check.verdict]}</span>
                </td>
                <td className="selectable qa-check__note" data-label="Note">
                  {check.note}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** The confirmation: what it tests, on whose computer, the model and the cost, the branch and the parts. */
export function StartQaDialog({ scope, title, suggested, onClose }: { scope: RunScope; title: string; suggested: string | null; onClose(): void }) {
  const askQa = useDecisions((s) => s.askQa);
  const me = useDecisions((s) => s.me?.login ?? null);
  const [branch, setBranch] = useState("");
  const [parts, setParts] = useState<QaPart[]>([...QA_PARTS]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const branchId = useId();
  const hintId = useId();
  const trimmed = branch.trim();
  const branchWrong = branchProblem(trimmed);
  const noPart = parts.length === 0;

  const toggle = (part: QaPart, on: boolean) =>
    setParts((held) => QA_PARTS.filter((p) => (p === part ? on : held.includes(p))));
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || branchWrong || noPart) return;
    setBusy(true);
    setError(null);
    try {
      await askQa(scope, { branch: trimmed || null, parts });
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={scope.kind === "everything" ? testEverythingTitle(scope.area) : `Start QA of ${scope.kind === "epic" ? scope.epic : title}`}
      description={qaWhat(scope, title, me)}
      onClose={onClose}
    >
      <form onSubmit={(e) => void submit(e)}>
        <div className="dialog-body qa-ask">
          <p className="qa-ask__cost">{QA_COST}</p>
          <label className="qa-ask__field" htmlFor={branchId}>
            <span>Branch of dashpay/platform</span>
            <input
              id={branchId}
              className="input mono"
              value={branch}
              placeholder={suggested ? `${suggested} (suggested from the milestones)` : "The default branch"}
              aria-describedby={hintId}
              aria-invalid={branchWrong ? true : undefined}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setBranch(e.target.value)}
            />
          </label>
          <p className="dim qa-ask__hint" id={hintId}>
            {branchWrong ?? (suggested ? `Empty: ${suggested}, from the epics' milestones, or the default branch when the clone has no such branch.` : QA_BRANCH_HINT)}
          </p>
          <fieldset className="qa-ask__parts">
            <legend>What to run</legend>
            {QA_PARTS.map((part) => (
              <label key={part} className="dl-check">
                <input type="checkbox" checked={parts.includes(part)} onChange={(e) => toggle(part, e.target.checked)} />
                <span>{QA_PART_LABEL[part]}</span>
              </label>
            ))}
            {noPart && (
              <p className="dim qa-ask__hint" role="status">
                Choose at least one part to test.
              </p>
            )}
          </fieldset>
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
          <button type="submit" className="btn primary" disabled={busy || branchWrong != null || noPart}>
            {busy ? "Asking…" : scope.kind === "everything" ? testEverythingLabel(scope.area) : START_QA}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** "QA" on an epic's page: a section of its own. */
export function Qa(props: QaProps) {
  const titleId = useId();
  return (
    <section className="dl-section qa" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        QA
      </h3>
      <QaBody {...props} />
    </section>
  );
}

/** The one QA button on a category's heading: opens the category's QA in a dialog (a sheet on a phone). */
export function CategoryQa({ category, title }: { category: string; title: string }) {
  const scope: RunScope = { kind: "category", category };
  const state = useDecisions((s) => s.qaRuns[runScopeKey(scope)]);
  const loadAll = useDecisions((s) => s.loadCategoryQaRuns);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  const [showing, setShowing] = useState(false);
  useEffect(() => {
    void loadAll();
  }, [loadAll, changes]);
  const latest = state?.runs?.latest;
  const waiting = latest && latest.state.state !== "done" ? RUN_STATE_LABEL[latest.state.state] : null;
  return (
    <>
      <button
        type="button"
        className="btn ghost rm-cat__action qa-open"
        aria-haspopup="dialog"
        aria-label={`QA of the category ${title}${waiting ? `, ${waiting.toLowerCase()}` : ""}`}
        onClick={() => setShowing(true)}
      >
        QA
        {waiting && <span className="qa-open__state"> · {waiting}</span>}
      </button>
      {showing && (
        <Dialog title={`QA of ${title}`} description="What QA on a local network showed of the category's open epics, and Start QA." onClose={() => setShowing(false)} size="lg">
          <div className="dialog-body">
            <QaBody scope={scope} title={title} />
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

/** The scope of "Test everything": every open epic, or those of `area`. */
export function everythingScope(area: RoadmapArea | null | undefined): RunScope {
  return area ? { kind: "everything", area } : { kind: "everything" };
}

/** "Test everything" on the Roadmap and on Goals: QA of every open epic in the area the screen shows (every area, or one), in a dialog (a sheet on a phone). */
export function TestEverything({ area = null }: { area?: RoadmapArea | null }) {
  const scope = everythingScope(area);
  const key = runScopeKey(scope);
  const state = useDecisions((s) => s.qaRuns[key]);
  const load = useDecisions((s) => s.loadQaRuns);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  const [showing, setShowing] = useState(false);
  useEffect(() => {
    void load(everythingScope(area));
  }, [load, changes, area]);
  const latest = state?.runs?.latest;
  const waiting = latest && latest.state.state !== "done" ? RUN_STATE_LABEL[latest.state.state] : null;
  const words = everythingWords(area);
  return (
    <>
      <button type="button" className="btn qa-everything" aria-haspopup="dialog" onClick={() => setShowing(true)}>
        {testEverythingLabel(area)}
        {waiting && <span className="qa-open__state"> · {waiting}</span>}
      </button>
      {showing && (
        <Dialog title={`QA of ${words}`} description={`What QA on a local network last showed of ${words}, and a run of them all.`} onClose={() => setShowing(false)} size="lg">
          <div className="dialog-body">
            <QaBody scope={scope} title={latest?.title ?? "Everything"} startLabel={testEverythingLabel(area)} />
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

/** What QA has shown of a goal's category (or of the epics in none, `category` null), as one line, from the Goals screen's one read of everything in `area`. Reads nothing itself. */
export function GoalQaLine({ category, area = null }: { category: string | null; area?: RoadmapArea | null }) {
  const part = useDecisions((s) => s.qaCoverage[runScopeKey(everythingScope(area))]?.coverage?.categories.find((held) => held.category === category));
  const now = useNow();
  const text = part ? partQaText(part.rollup, now) : null;
  if (!part || !text) return null;
  return (
    <p className={`qa-line qa-goal ${part.rollup.neverRun === part.rollup.epics ? "neverRun" : "tested"}`} title={exactLocal(part.rollup.lastEndedAt) ?? undefined}>
      <span className="qa-line__label">{PART_QA_LABEL}</span> {text}
    </p>
  );
}

/** "Start QA" on a goal's card: QA of the category, through the same confirmation, with the branch the Goals screen's read suggests. While the category's run waits or runs, it says so and asks nothing. */
export function StartQaOnGoal({ category, title, area = null }: { category: string; title: string; area?: RoadmapArea | null }) {
  const scope: RunScope = { kind: "category", category };
  const state = useDecisions((s) => s.qaRuns[runScopeKey(scope)]);
  const suggested = useDecisions(
    (s) => s.qaCoverage[runScopeKey(everythingScope(area))]?.coverage?.categories.find((held) => held.category === category)?.branch ?? null,
  );
  const loadAll = useDecisions((s) => s.loadCategoryQaRuns);
  const changes = useDecisions((s) => s.roadmapRunChanges);
  const [asking, setAsking] = useState(false);
  useEffect(() => {
    // Every card asks at once: one read answers them all.
    void loadAll();
  }, [loadAll, changes]);
  const latest = state?.runs?.latest;
  const waiting = latest && latest.state.state !== "done" ? RUN_STATE_LABEL[latest.state.state] : null;
  return (
    <>
      <button
        type="button"
        className="btn ghost qa-start"
        aria-haspopup="dialog"
        disabled={waiting != null}
        aria-label={`${START_QA} of the category ${title}${waiting ? `: its QA run is ${waiting.toLowerCase()}` : ""}`}
        onClick={() => setAsking(true)}
      >
        {START_QA}
        {waiting && <span className="qa-open__state"> · {waiting}</span>}
      </button>
      {asking && <StartQaDialog scope={scope} title={title} suggested={suggested} onClose={() => setAsking(false)} />}
    </>
  );
}
