// One question a person asked another: the question and where it stands;
// who asked whom; the context; the answer once there is one; what waits on
// the answer, as links; the T3 Code threads it tells. Then "Your move", the
// moves the backend offers the viewer. Below: the exchange, oldest first,
// each step as one plain sentence.
//
// Nothing here decides a rule. Whose answer it waits on and the viewer's
// moves are the backend's view.

import { useEffect, useId } from "react";
import { useDecisions } from "../state/store";
import type { Question, QuestionStep, QuestionView } from "../types";
import { partyTextFor } from "../lib/expectationText";
import { answerLine, questionStepSentence, questionWaitsOnText } from "../lib/questionText";
import { sameLogin } from "../lib/text";
import { exactLocal, relativeAgo } from "../../lib/format";
import { focusIsBusy, isDialogActive } from "../../lib/keys";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { AnswerOverdueTag, QuestionStatePill } from "./Marks";
import { AboutPanel } from "./ExpectationPage";
import { QuestionMoves } from "./QuestionMoves";
import { PhoneScreen } from "./PhoneScreen";
import "./DecisionPage.css";
import "./ExpectationPage.css";
import "./QuestionPage.css";

interface QuestionPageProps {
  id: string;
  /** Where Back goes, in words: "Questions". */
  backLabel: string;
  onBack(): void;
  onOpenDecision(id: string): void;
}

export function QuestionPage({ id, backLabel, onBack, onOpenDecision }: QuestionPageProps) {
  const isPhone = useIsPhone();
  const load = useDecisions((s) => s.loadQuestion);
  const changes = useDecisions((s) => s.questionChanges);
  const view = useDecisions(
    (s) => s.questions[id] ?? s.questionList.items.find((v) => v.question.id === id) ?? s.needsMeQuestions.find((v) => v.question.id === id),
  );
  const missing = useDecisions((s) => s.questionMissing[id]);

  // Read it when it opens, and again whenever a question changes.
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
    <QuestionBody view={view} onOpenDecision={onOpenDecision} />
  ) : (
    <p className="dl-page__wait" role="status">
      {missing ?? "Loading the question…"}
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
    <article className="dl-page" aria-label={`Question ${id}`}>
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

function QuestionBody({ view, onOpenDecision }: { view: QuestionView; onOpenDecision(id: string): void }) {
  const q = view.question;
  const me = useDecisions((s) => s.me?.login ?? null);
  const notice = useDecisions((s) => s.questionNotices[q.id]);
  const dismissNotice = useDecisions((s) => s.dismissQuestionNotice);
  const now = useNow();
  const waits = questionWaitsOnText(view, me);

  return (
    <div className="dl-body ex-body">
      <header className="dl-head">
        <div className="dl-head__marks">
          <span className="mono dl-head__id selectable">{q.id}</span>
          <QuestionStatePill state={q.state.state} />
          {view.responseOverdue && <AnswerOverdueTag />}
        </div>
        <h2 className="dl-head__question selectable">{q.question}</h2>
        {q.context && <p className="dl-head__why selectable">{q.context}</p>}
        <dl className="dl-head__facts">
          <div>
            <dt>Asked by</dt>
            <dd>{sameLogin(q.askedBy, me) ? `You (${q.askedBy})` : q.askedBy}</dd>
          </div>
          <div>
            <dt>Asked of</dt>
            <dd>{partyTextFor(q.askedOf, me)}</dd>
          </div>
          <div>
            <dt>When</dt>
            <dd title={exactLocal(q.createdAt) ?? undefined}>{relativeAgo(q.createdAt, now)}</dd>
          </div>
          {waits && (
            <div>
              <dt>Answer</dt>
              <dd>{waits}</dd>
            </div>
          )}
          {q.project && (
            <div>
              <dt>Project</dt>
              <dd>{q.project}</dd>
            </div>
          )}
        </dl>
      </header>

      {notice && (
        <div className="dl-notice" role="status">
          <span>{notice}</span>
          <button type="button" className="btn ghost" onClick={() => dismissNotice(q.id)}>
            OK
          </button>
        </div>
      )}

      <TheAnswer question={q} now={now} />

      {q.blocks.length > 0 && <AboutPanel about={q.blocks} onOpenDecision={onOpenDecision} title="What waits on the answer" />}

      <Threads question={q} />

      <QuestionMoves view={view} />

      <Exchange steps={q.exchange} choices={q.choices} now={now} />
    </div>
  );
}

function TheAnswer({ question, now }: { question: Question; now: number }) {
  const titleId = useId();
  if (question.state.state !== "answered") return null;
  const answer = question.state.answer;
  return (
    <section className="dl-section qn-answer" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        The answer
      </h3>
      <p className="qn-answer__text selectable">{answerLine(answer, question.choices)}</p>
      <p className="dim ex-none">
        {answer.by} answered <span title={exactLocal(answer.at) ?? undefined}>{relativeAgo(answer.at, now)}</span>.
        {question.answers > 1 && " The answer was changed; the earlier one is in the exchange below."}
      </p>
    </section>
  );
}

function Threads({ question }: { question: Question }) {
  const titleId = useId();
  if (question.threads.length === 0) return null;
  const answered = question.state.state === "answered";
  // A computer takes the answer in the register before it sends anything.
  const taken = question.told != null && question.told.answer >= question.answers;
  // Said in words, never by a mark alone.
  const status = !answered
    ? question.state.state === "withdrawn"
      ? "The question was withdrawn, so they are told nothing."
      : "Each gets one message with the answer once there is one."
    : taken
      ? `A computer of ${question.askedBy} took this answer to send it to them.`
      : `Not sent yet. A computer of ${question.askedBy} sends it while “This computer carries out decisions” is on.`;
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        Threads it tells
      </h3>
      <ul className="ex-plain">
        {question.threads.map((thread) => (
          <li key={thread}>
            <span className="mono selectable">{thread}</span>
          </li>
        ))}
      </ul>
      <p className="dim ex-none">{status}</p>
    </section>
  );
}

function Exchange({ steps, choices, now }: { steps: QuestionStep[]; choices: string[]; now: number }) {
  const titleId = useId();
  let answersSoFar = 0;
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        The exchange
      </h3>
      <ol className="ex-exchange">
        {steps.map((step, i) => {
          const changed = step.kind === "answered" && answersSoFar++ > 0;
          return (
            <li key={i} className="ex-exchange__step">
              <span className="ex-exchange__text selectable">{questionStepSentence(step, choices, changed)}</span>{" "}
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
