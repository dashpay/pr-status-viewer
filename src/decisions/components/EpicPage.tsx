// One epic of the roadmap: its title and where it stands; its category, its
// project, its areas (with "guessed from its project" when none were set),
// the version it is planned for (with where a guessed one came from), how
// many of its items are done, and who made it; its summary; its GitHub
// issue as a link, with what an app last saw of it there. Then "Why it
// slipped" (`WhyItSlipped`): the backend's slip, causes first. Then "In its
// way": the open decisions, questions and expectations that hold it up, each
// as the row its own list shows, opening its page. Then "What belongs to it",
// grouped by kind: an issue or a pull request opens on GitHub, with the title
// an app last saw (tasks stay on GitHub); a decision, a question or an
// expectation opens its page. Each item says where it stands as the backend
// says it (Done with its day, Dropped, Open, Not read yet), who joined it,
// and can be taken out. Last, "Add
// something": one field for a reference, a link or an id.
//
// Nothing here decides a rule. What is in the epic's way is the backend's
// view, and so is every refusal: when the register says an issue is in
// another epic, the page offers "Move it here". Nothing is written to GitHub.

import { lazy, Suspense, useEffect, useId, useState, type FormEvent } from "react";
import type { WhyItSlippedProps } from "./WhyItSlipped";
import { toDecisionsError } from "../api";
import { useDecisions } from "../state/store";
import type { EpicItem, EpicItemState, EpicJoin, EpicView } from "../types";
import {
  ITEM_GROUPS,
  ITEM_INPUT_HINT,
  doneText,
  epicAreasText,
  issueText,
  itemStateText,
  itemSentence,
  itemText,
  itemUrl,
  joinedByText,
  observedParts,
  parseItemInput,
  sourceText,
} from "../lib/roadmapText";
import { epicVersionText } from "../lib/goalText";
import { githubUrl } from "../lib/text";
import { exactLocal, relativeAgo } from "../../lib/format";
import { focusIsBusy, isDialogActive } from "../../lib/keys";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { DecisionRow } from "./DecisionRow";
import { EpicEditDialog } from "./EpicDialogs";
import { ExpectationRow } from "./ExpectationRow";
import { EpicSourceTag, EpicStatePill } from "./Marks";
import { PhoneScreen } from "./PhoneScreen";
import { ExternalLink } from "./PrLine";
import { QuestionRow } from "./QuestionRow";
import { QaOnEpic } from "./QaLazy";
import { WhatsLeftOnEpic } from "./WhatsLeftLazy";
import "./DecisionPage.css";
import "./ExpectationPage.css";
import "./OptionFields.css";
import "./EpicPage.css";

interface EpicPageProps {
  id: string;
  /** Where Back goes, in words: "Roadmap". */
  backLabel: string;
  onBack(): void;
  onOpenDecision(id: string): void;
  onOpenQuestion(id: string): void;
  onOpenExpectation(id: string): void;
}

type Opens = Pick<EpicPageProps, "onOpenDecision" | "onOpenQuestion" | "onOpenExpectation">;

// "Why it slipped" is a chunk of its own, which keeps the web page's main
// chunk under 500 kB. The page fetches it as it opens, while the epic is read.
// When the chunk cannot be fetched (a web page left open across a release, or
// no network), the section says so in one line and the rest of the page stays.
const loadWhyItSlipped = () =>
  import("./WhyItSlipped").then(
    (m) => ({ default: m.WhyItSlipped }),
    () => ({ default: SlipNotLoaded }),
  );
const WhyItSlipped = lazy(loadWhyItSlipped);

/** What shows in place of "Why it slipped" when its code could not be fetched. */
const SLIP_NOT_LOADED = "This part of the page could not be loaded. Reload the page to see it.";

function SlipNotLoaded(_: WhyItSlippedProps) {
  const titleId = useId();
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Why it slipped
      </h3>
      <p className="dim ex-none" role="status">
        {SLIP_NOT_LOADED}
      </p>
    </section>
  );
}

export function EpicPage({ id, backLabel, onBack, ...opens }: EpicPageProps) {
  const isPhone = useIsPhone();
  const load = useDecisions((s) => s.loadEpic);
  const loadRoadmap = useDecisions((s) => s.loadRoadmap);
  const changes = useDecisions((s) => s.roadmapChanges);
  const view = useDecisions((s) => s.epics[id]);
  const missing = useDecisions((s) => s.epicMissing[id]);

  // Read it when it opens, and again whenever the roadmap, or what can be in
  // an epic's way, changes. The roadmap is read with it: the page names the
  // epic's category by its title, and the list behind the page stays current.
  useEffect(() => {
    void load(id);
    void loadRoadmap();
  }, [id, load, loadRoadmap, changes]);
  useEffect(() => {
    void loadWhyItSlipped();
  }, []);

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
    <EpicBody view={view} {...opens} />
  ) : (
    <p className="dl-page__wait" role="status">
      {missing ?? "Loading the epic…"}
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
    <article className="dl-page" aria-label={`Epic ${id}`}>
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

function EpicBody({ view, ...opens }: { view: EpicView } & Opens) {
  const epic = view.epic;
  const me = useDecisions((s) => s.me?.login ?? null);
  const notice = useDecisions((s) => s.epicNotices[epic.id]);
  const dismissNotice = useDecisions((s) => s.dismissEpicNotice);
  const category = useDecisions((s) => s.roadmap.view?.categories.find((c) => c.category.name === epic.category)?.category.title);
  const [editing, setEditing] = useState(false);
  const now = useNow();
  const seen = observedParts(epic.observed);

  return (
    <div className="dl-body ex-body">
      <header className="dl-head">
        <div className="dl-head__marks">
          <span className="mono dl-head__id selectable">{epic.id}</span>
          <EpicStatePill state={epic.state.state} />
          <EpicSourceTag source={epic.madeBy} />
        </div>
        <h2 className="dl-head__question selectable">{epic.title}</h2>
        {epic.summary && <p className="dl-head__why selectable">{epic.summary}</p>}
        <dl className="dl-head__facts">
          <div>
            <dt>Category</dt>
            <dd>{epic.category ? (category ?? epic.category) : "None"}</dd>
          </div>
          {epic.project && (
            <div>
              <dt>Project</dt>
              <dd>{epic.project}</dd>
            </div>
          )}
          {view.areas?.length > 0 && (
            <div>
              <dt>Areas</dt>
              <dd>{epicAreasText(view)}</dd>
            </div>
          )}
          {epicVersionText(view) && (
            <div>
              <dt>Version</dt>
              <dd>{epicVersionText(view)}</dd>
            </div>
          )}
          {view.progress && doneText(view.progress.all) && (
            <div>
              <dt>Progress</dt>
              <dd>{doneText(view.progress.all)}</dd>
            </div>
          )}
          <div>
            <dt>Made by</dt>
            <dd title={exactLocal(epic.createdAt) ?? undefined}>
              {sourceText(epic.madeBy, me)}, {relativeAgo(epic.createdAt, now)}
            </dd>
          </div>
          {epic.state.state !== "open" && (
            <div>
              <dt>{epic.state.state === "done" ? "Done" : "Dropped"}</dt>
              <dd title={exactLocal(epic.state.at) ?? undefined}>{relativeAgo(epic.state.at, now)}</dd>
            </div>
          )}
        </dl>
        {epic.anchor && (
          <p className="rm-issue">
            <span className="dim">GitHub issue</span>{" "}
            <ExternalLink href={epic.observed?.url ?? githubUrl(epic.anchor.repo, epic.anchor.number, "issues")}>
              <span className="mono">{issueText(epic.anchor)}</span>
            </ExternalLink>
            {epic.observed ? (
              <span className="rm-issue__seen">
                {" "}
                · {[epic.observed.open ? "Open on GitHub" : null, ...seen].filter(Boolean).join(" · ")}
                <span className="dim" title={exactLocal(epic.observed.observedAt) ?? undefined}>
                  {" "}
                  · last seen {relativeAgo(epic.observed.observedAt, now)}
                </span>
              </span>
            ) : (
              <span className="dim"> · not seen on GitHub yet</span>
            )}
          </p>
        )}
      </header>

      <div className="dl-bar">
        <button type="button" className="btn" aria-haspopup="dialog" onClick={() => setEditing(true)}>
          Edit
        </button>
      </div>

      {notice && (
        <div className="dl-notice" role="status">
          <span>{notice}</span>
          <button type="button" className="btn ghost" onClick={() => dismissNotice(epic.id)}>
            OK
          </button>
        </div>
      )}

      {view.slip && (
        <Suspense fallback={null}>
          <WhyItSlipped slip={view.slip} me={me} now={now} {...opens} />
        </Suspense>
      )}
      <WhatsLeftOnEpic epic={epic.id} closed={epic.state.state !== "open"} />
      <QaOnEpic epic={epic.id} title={epic.title} closed={epic.state.state !== "open"} />
      <InTheWay view={view} me={me} now={now} {...opens} />
      <Belongs view={view} me={me} {...opens} />
      <AddSomething view={view} />

      {editing && <EpicEditDialog view={view} onClose={() => setEditing(false)} />}
    </div>
  );
}

/** A record that could not be shown as its row: its id, which still opens it. */
function PlainRow({ id, onOpen }: { id: string; onOpen(id: string): void }) {
  return (
    <button type="button" className="dl-row" data-dl-row={id} onClick={() => onOpen(id)}>
      <span className="dl-row__main">
        <span className="dl-row__title">
          <span className="mono">{id}</span>
        </span>
      </span>
    </button>
  );
}

function InTheWay({ view, me, now, onOpenDecision, onOpenQuestion, onOpenExpectation }: { view: EpicView; me: string | null; now: number } & Opens) {
  const titleId = useId();
  const way = view.inTheWay;
  const decisions = useDecisions((s) => s.views);
  const open = useDecisions((s) => s.open);
  const questions = useDecisions((s) => s.questions);
  const expectations = useDecisions((s) => s.expectations);
  const nothing = way.decisions.length + way.questions.length + way.expectations.length === 0;
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        In its way
      </h3>
      {nothing ? (
        <p className="dim ex-none">Nothing is in its way.</p>
      ) : (
        <div className="ex-subs rm-way">
          {way.decisions.map((id) => {
            const found = decisions[id] ?? open.find((v) => v.decision.id === id);
            return found ? <DecisionRow key={id} view={found} now={now} onOpen={onOpenDecision} showStatus /> : <PlainRow key={id} id={id} onOpen={onOpenDecision} />;
          })}
          {way.questions.map((id) =>
            questions[id] ? <QuestionRow key={id} view={questions[id]} me={me} onOpen={onOpenQuestion} /> : <PlainRow key={id} id={id} onOpen={onOpenQuestion} />,
          )}
          {way.expectations.map((id) =>
            expectations[id] ? (
              <ExpectationRow key={id} view={expectations[id]} me={me} onOpen={onOpenExpectation} />
            ) : (
              <PlainRow key={id} id={id} onOpen={onOpenExpectation} />
            ),
          )}
        </div>
      )}
    </section>
  );
}

function Belongs({ view, me, onOpenDecision, onOpenQuestion, onOpenExpectation }: { view: EpicView; me: string | null } & Opens) {
  const titleId = useId();
  const leaveEpic = useDecisions((s) => s.leaveEpic);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const epic = view.epic;

  const takeOut = async (join: EpicJoin) => {
    setBusy(itemText(join.item));
    setError(null);
    try {
      await leaveEpic(epic.id, epic.version, join.item);
    } catch (e) {
      const failed = toDecisionsError(e);
      // The page already says that it changed.
      setError(failed.code === "version_conflict" ? null : (failed.problems[0]?.message ?? failed.message));
    } finally {
      setBusy(null);
    }
  };
  /** Where an item stands, as the backend says it, found by what it is. */
  const stateOf = (item: EpicItem): EpicItemState | undefined =>
    view.itemStates?.find((entry) => entry.item.kind === item.kind && itemText(entry.item).toLowerCase() === itemText(item).toLowerCase());
  const openItem = (item: EpicItem) => {
    if (item.kind === "decision") onOpenDecision(item.decision);
    else if (item.kind === "question") onOpenQuestion(item.question);
    else if (item.kind === "expectation") onOpenExpectation(item.expectation);
  };

  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        What belongs to it
      </h3>
      {epic.items.length === 0 ? (
        <p className="dim ex-none">Nothing belongs to it yet.</p>
      ) : (
        ITEM_GROUPS.map(({ kind, title }) => {
          const joins = epic.items.filter((join) => join.item.kind === kind);
          if (joins.length === 0) return null;
          return (
            <div key={kind} className="rm-group" role="group" aria-label={title}>
              <h4 className="rm-group__title">
                {title} <span className="dl-fold__count">{joins.length}</span>
              </h4>
              <ul className="rm-items">
                {joins.map((join) => {
                  const text = itemText(join.item);
                  const url = itemUrl(join.item);
                  const standing = stateOf(join.item);
                  return (
                    <li key={text} className="rm-item">
                      {url ? (
                        <ExternalLink href={url}>
                          <span className="mono">{text}</span>
                        </ExternalLink>
                      ) : (
                        <button type="button" className="dl-textlink mono" onClick={() => openItem(join.item)}>
                          {text}
                        </button>
                      )}{" "}
                      {join.seen && <span className="rm-item__title selectable">{join.seen.title}</span>}{" "}
                      {standing && (
                        <span className={`rm-item__state ${standing.state}`} title={standing.at ? (exactLocal(standing.at) ?? undefined) : undefined}>
                          {itemStateText(standing.state, standing.at)}
                        </span>
                      )}{" "}
                      <span className="dim rm-item__by">{joinedByText(join.by, me)}</span>{" "}
                      <button
                        type="button"
                        className="btn ghost rm-item__out"
                        disabled={busy != null}
                        aria-label={`Take out ${itemSentence(join.item)}`}
                        onClick={() => void takeOut(join)}
                      >
                        {busy === text ? "Taking out…" : "Take out"}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          );
        })
      )}
      {error && (
        <p className="dialog-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/** One field that takes an issue or pull request reference or link, or the id of a decision, a question or an expectation. */
function AddSomething({ view }: { view: EpicView }) {
  const titleId = useId();
  const base = useId();
  const joinEpic = useDecisions((s) => s.joinEpic);
  const [text, setText] = useState("");
  const [shortIs, setShortIs] = useState<"issue" | "pullRequest">("issue");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The item the register said is in another epic: it can be moved here.
  const [elsewhere, setElsewhere] = useState<EpicItem | null>(null);
  const epic = view.epic;

  const join = async (item: EpicItem, move: boolean) => {
    setBusy(true);
    setError(null);
    try {
      await joinEpic(epic.id, epic.version, item, move);
      setText("");
      setElsewhere(null);
    } catch (e) {
      const failed = toDecisionsError(e);
      const movable = failed.code === "invalid_transition" && failed.problems.some((p) => p.field === "move");
      setElsewhere(movable ? item : null);
      // The page already says that it changed.
      setError(failed.code === "version_conflict" ? null : (failed.problems[0]?.message ?? failed.message));
    } finally {
      setBusy(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const item = parseItemInput(text, shortIs);
    setElsewhere(null);
    if (typeof item === "string") {
      setError(item);
      return;
    }
    void join(item, false);
  };

  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Add something
      </h3>
      <form className="rm-add" onSubmit={submit} noValidate>
        <div className="dl-field rm-add__what">
          <label className="sr-only" htmlFor={`${base}-text`}>
            What to add
          </label>
          <input
            id={`${base}-text`}
            className="input"
            placeholder="owner/name#123, a github.com link, or D-12"
            autoComplete="off"
            spellCheck={false}
            value={text}
            aria-invalid={error ? true : undefined}
            aria-describedby={`${base}-hint`}
            onChange={(event) => {
              setText(event.target.value);
              setElsewhere(null);
            }}
          />
        </div>
        <div className="dl-field">
          <label className="sr-only" htmlFor={`${base}-kind`}>
            What owner/name#123 names
          </label>
          <select id={`${base}-kind`} className="input" value={shortIs} onChange={(event) => setShortIs(event.target.value as "issue" | "pullRequest")}>
            <option value="issue">Issue</option>
            <option value="pullRequest">Pull request</option>
          </select>
        </div>
        <button type="submit" className="btn" disabled={busy || !text.trim()}>
          {busy ? "Adding…" : "Add"}
        </button>
      </form>
      <p className="dl-field__hint dim" id={`${base}-hint`}>
        {ITEM_INPUT_HINT} A link says by itself which of the two it is.
      </p>
      {error && (
        <div className="rm-add__problem" role="alert">
          <span className="dialog-error">{error}</span>
          {elsewhere && (
            <button type="button" className="btn" disabled={busy} onClick={() => void join(elsewhere, true)}>
              Move it here
            </button>
          )}
        </div>
      )}
    </section>
  );
}
