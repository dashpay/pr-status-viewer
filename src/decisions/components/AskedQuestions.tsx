// Questions: what people ask each other. Not "Ask the grader"
// (`Questions.tsx`), which puts a question to a grading thread: these are
// plain questions from one person to another, kept in the team's service.
//
// A switch between the open ones and the closed ones, then three sections,
// each only when it has rows: the ones that wait on the viewer, the ones the
// viewer asked, and everyone else's.
//
// When the team's service is not connected the list says so in one line.

import { useEffect, useMemo } from "react";
import { QUESTIONS_NEED_SERVICE, useDecisions } from "../state/store";
import { useOpenQuestion } from "../useNav";
import { QUESTIONS } from "../nav";
import { questionSections } from "../lib/questionList";
import { countText } from "../lib/text";
import { QuestionRow } from "./QuestionRow";
import { EmptyLine, FoldSection, onRowKeys, Toolbar } from "./ListParts";
import "./AskedQuestions.css";

export function AskedQuestions() {
  const list = useDecisions((s) => s.questionList);
  const load = useDecisions((s) => s.loadQuestions);
  const me = useDecisions((s) => s.me?.login ?? null);
  const setDialog = useDecisions((s) => s.setDialog);
  const openQuestion = useOpenQuestion();

  useEffect(() => {
    void load();
  }, [load]);

  const sections = useMemo(() => questionSections(list.items, me), [list.items, me]);
  const go = (id: string) => openQuestion(id, QUESTIONS);
  const closed = list.show === "closed";

  let body;
  if (list.unavailable) body = <EmptyLine>{QUESTIONS_NEED_SERVICE}</EmptyLine>;
  else if (list.error) body = <EmptyLine>{list.error}</EmptyLine>;
  else if (!list.loaded || (list.loading && list.items.length === 0)) body = <EmptyLine>Loading questions…</EmptyLine>;
  else if (list.items.length === 0) body = <EmptyLine>{closed ? "No question is closed yet." : "No question is open."}</EmptyLine>;
  else {
    body = sections.map((section) => (
      <FoldSection key={section.key} title={section.title} count={section.rows.length} folded={false}>
        {section.rows.map((view) => (
          <QuestionRow key={view.question.id} view={view} me={me} onOpen={go} />
        ))}
      </FoldSection>
    ));
  }

  return (
    <section className="dl-screen" aria-label="Questions" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          list.unavailable ? undefined : (
            <button type="button" className="btn" onClick={() => setDialog({ kind: "askQuestion" })}>
              Ask a question
            </button>
          )
        }
      >
        <div className="seg qn-list__seg" role="group" aria-label="Which questions">
          <button type="button" aria-pressed={!closed} onClick={() => void load("open")}>
            Open
          </button>
          <button type="button" aria-pressed={closed} onClick={() => void load("closed")}>
            Closed
          </button>
        </div>
        {list.loaded && !list.unavailable && !list.error && (
          <span className="dim">
            {countText(list.items.length, "question", "questions")} {closed ? "closed" : "open"}
          </span>
        )}
      </Toolbar>
      {body}
    </section>
  );
}
