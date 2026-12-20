// Needs me: first the expectations that need the viewer (one that waits on
// their answer, or one they agreed to that is late or due soon), because
// someone else's plan waits on each. Then the questions that wait on the
// viewer, each marked with whom it is from. Then the viewer's decisions
// waiting for them, in the backend's order, then their decisions that are not
// ready yet (draft or grading) and the deferred ones, each folded away.

import { useId, useMemo } from "react";
import { useDecisions } from "../state/store";
import { useOpenDecision, useOpenExpectation, useOpenQuestion } from "../useNav";
import { NEEDS_ME } from "../nav";
import { countText, sameLogin } from "../lib/text";
import { needsMeMark } from "../lib/questionText";
import { useNow } from "../../lib/useNow";
import { DecisionRow } from "./DecisionRow";
import { ExpectationRow } from "./ExpectationRow";
import { QuestionRow } from "./QuestionRow";
import { EmptyLine, FoldSection, ListHead, onRowKeys, Toolbar } from "./ListParts";

export function NeedsMe() {
  const needsMe = useDecisions((s) => s.needsMe);
  // Which expectations need the viewer is the backend's `criticalForMe`.
  const expectations = useDecisions((s) => s.needsMeExpectations);
  // Which questions wait on the viewer is the backend's `needsMe`.
  const questions = useDecisions((s) => s.needsMeQuestions);
  const open = useDecisions((s) => s.open);
  const me = useDecisions((s) => s.me?.login ?? null);
  const setDialog = useDecisions((s) => s.setDialog);
  // The web page's bar has its own "New decision" on every screen.
  const web = useDecisions((s) => s.mode === "web");
  const openDecision = useOpenDecision();
  const openExpectation = useOpenExpectation();
  const openQuestion = useOpenQuestion();
  const now = useNow();
  const expectationsHead = useId();
  const questionsHead = useId();
  const decisionsHead = useId();

  const mine = useMemo(() => open.filter((v) => sameLogin(v.decision.decider, me)), [open, me]);
  const notReady = mine.filter((v) => v.decision.status.state === "draft" || v.decision.status.state === "grading");
  const deferred = mine.filter((v) => v.decision.status.state === "deferred");
  const go = (id: string) => openDecision(id, NEEDS_ME);
  const goExpectation = (id: string) => openExpectation(id, NEEDS_ME);
  const goQuestion = (id: string) => openQuestion(id, NEEDS_ME);
  const needYou = expectations.length > 0;
  const forYou = questions.length > 0;
  // The decisions get a heading of their own once another list sits above them.
  const above = needYou || forYou;

  return (
    <section className="dl-screen" aria-label="Needs me" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          web ? undefined : (
            <button type="button" className="btn" onClick={() => setDialog({ kind: "new" })}>
              New decision
            </button>
          )
        }
      >
        {needYou && (
          <span className="dim">
            {expectations.length === 1 ? "1 expectation needs you" : `${expectations.length} expectations need you`}
          </span>
        )}
        {forYou && <span className="dim">{questions.length === 1 ? "1 question for you" : `${questions.length} questions for you`}</span>}
        {(needsMe.length > 0 || !above) && (
          <span className="dim">{needsMe.length === 0 ? "Nothing waiting" : `${countText(needsMe.length, "decision", "decisions")} waiting for you`}</span>
        )}
      </Toolbar>
      {needYou && (
        <>
          <ListHead id={expectationsHead} title="Expectations that need you" count={expectations.length} />
          <div role="list" aria-labelledby={expectationsHead}>
            {expectations.map((view) => (
              <div role="listitem" key={view.expectation.id}>
                <ExpectationRow view={view} me={me} onOpen={goExpectation} />
              </div>
            ))}
          </div>
        </>
      )}
      {forYou && (
        <>
          <ListHead id={questionsHead} title="Questions for you" count={questions.length} />
          <div role="list" aria-labelledby={questionsHead}>
            {questions.map((view) => (
              <div role="listitem" key={view.question.id}>
                <QuestionRow view={view} me={me} onOpen={goQuestion} mark={needsMeMark(view, me)} />
              </div>
            ))}
          </div>
        </>
      )}
      {needsMe.length === 0 ? (
        !above && <EmptyLine>Nothing is waiting on you.</EmptyLine>
      ) : (
        <>
          {above && <ListHead id={decisionsHead} title="Decisions waiting for you" count={needsMe.length} />}
          <div role="list" aria-label="Decisions waiting for you">
            {needsMe.map((view) => (
              <div role="listitem" key={view.decision.id}>
                <DecisionRow view={view} now={now} onOpen={go} />
              </div>
            ))}
          </div>
        </>
      )}
      {notReady.length > 0 && (
        <FoldSection title="Grading" hint="On its way to you" count={notReady.length}>
          {notReady.map((view) => (
            <DecisionRow key={view.decision.id} view={view} now={now} onOpen={go} showStatus />
          ))}
        </FoldSection>
      )}
      {deferred.length > 0 && (
        <FoldSection title="Deferred" count={deferred.length}>
          {deferred.map((view) => (
            <DecisionRow key={view.decision.id} view={view} now={now} onOpen={go} showStatus />
          ))}
        </FoldSection>
      )}
    </section>
  );
}
