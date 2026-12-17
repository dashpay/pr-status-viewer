// One question in a list: where it stands and the question on the first
// line, with "Answer overdue" when its answer is; its id, who asked whom and
// whose answer it waits on on the second; the answer in short on the right
// once there is one. On Needs me a row also says whom it is from. A press
// opens it.

import { memo } from "react";
import type { QuestionView } from "../types";
import { askedText, questionWaitsOnText, shortAnswer } from "../lib/questionText";
import { AnswerOverdueTag, QuestionStatePill } from "./Marks";
import "./DecisionRow.css";
import "./QuestionRow.css";

interface QuestionRowProps {
  view: QuestionView;
  /** The viewer's login, to say "you". */
  me: string | null;
  onOpen(id: string): void;
  /** What marks it on Needs me: "Question from sam". */
  mark?: string;
}

function QuestionRowImpl({ view, me, onOpen, mark }: QuestionRowProps) {
  const q = view.question;
  const waits = questionWaitsOnText(view, me);
  const answer = shortAnswer(q);
  return (
    <button type="button" className="dl-row qn-row" data-dl-row={q.id} onClick={() => onOpen(q.id)}>
      <span className="dl-row__main">
        {/* The spaces between parts keep the row's accessible name readable; flex layout ignores them. */}
        <span className="dl-row__title">
          {mark && (
            <>
              <span className="dl-tag qn-row__mark">{mark}</span>{" "}
            </>
          )}
          <QuestionStatePill state={q.state.state} /> <span className="dl-row__question">{q.question}</span>{" "}
          {view.responseOverdue && <AnswerOverdueTag />}
        </span>{" "}
        <span className="dl-row__sub">
          <span className="mono">{q.id}</span>
          <span> · {askedText(q, me)}</span>
          {waits && <span className="qn-row__waits"> · {waits}</span>}
        </span>
      </span>{" "}
      <span className="dl-row__pick qn-row__answer">
        {answer != null && (
          <>
            <span className="dim">Answer</span> <span className="qn-row__said">{answer}</span>
          </>
        )}
      </span>
    </button>
  );
}

export const QuestionRow = memo(QuestionRowImpl);
