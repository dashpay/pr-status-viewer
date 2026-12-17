// Words for questions: core's own labels (`State::label`, `MoveKind::label`
// and the label of a changed answer) and plain sentences for what the backend
// sends. Pure. Nothing here decides a rule: whose answer a question waits on
// and which moves the viewer has come from the backend's view.

import type { Question, QuestionAnswer, QuestionMoveKind, QuestionState, QuestionStep, QuestionView } from "../types";
import { answersFor, partyTextFor } from "./expectationText";
import { sameLogin } from "./text";

/** Core's `State::label`: the words on the pill beside a question. */
export const QUESTION_STATE_LABEL: Record<QuestionState["state"], string> = {
  asked: "Asked",
  clarifying: "Asked back",
  answered: "Answered",
  withdrawn: "Withdrawn",
};

/** Core's `MoveKind::label`: the words on each move's button. */
export const QUESTION_MOVE_LABEL: Record<QuestionMoveKind, string> = {
  answer: "Answer",
  askBack: "Ask back",
  clarify: "Reply",
  addContext: "Add context",
  withdraw: "Withdraw",
};

/** Core's `CHANGE_ANSWER_LABEL`: the answer button once there is an answer. */
export const CHANGE_ANSWER_LABEL = "Change the answer";

/** Core's `MoveKind::label_in`: answering a question that has an answer changes it. */
export function questionMoveLabel(kind: QuestionMoveKind, state: QuestionState): string {
  return kind === "answer" && state.state === "answered" ? CHANGE_ANSWER_LABEL : QUESTION_MOVE_LABEL[kind];
}

/** The one line shown beside "Answer in your own words" and the like. */
export const OWN_WORDS_LABEL = "Answer in your own words";

/** "sam asked the crypto team (petra)", "You asked petra", "sam asked you". */
export function askedText(q: Pick<Question, "askedBy" | "askedOf">, me: string | null = null): string {
  const by = sameLogin(q.askedBy, me) ? "You" : q.askedBy;
  return `${by} asked ${partyTextFor(q.askedOf, me)}`;
}

/** Core's `Answer::describe`: the choice, the words, or the choice with its note after a colon. */
export function answerLine(answer: Pick<QuestionAnswer, "choice" | "text">, choices: readonly string[]): string {
  const choice = answer.choice != null ? choices[answer.choice] : undefined;
  if (choice !== undefined) return answer.text ? `${choice}: ${answer.text}` : choice;
  return answer.text ?? "";
}

/** The answer cut to fit a row, or null while there is none. */
export function shortAnswer(q: Question, max = 80): string | null {
  if (q.state.state !== "answered") return null;
  const line = answerLine(q.state.answer, q.choices).replace(/\s+/g, " ").trim();
  if ([...line].length <= max) return line;
  return `${[...line].slice(0, max - 1).join("").trimEnd()}…`;
}

/** "Waits on you", "Waits on petra", or null when it waits on nobody. */
export function questionWaitsOnText(view: Pick<QuestionView, "waitsOn">, me: string | null): string | null {
  if (!view.waitsOn) return null;
  return sameLogin(view.waitsOn, me) ? "Waits on you" : `Waits on ${view.waitsOn}`;
}

/**
 * How a question that waits on the viewer is marked on Needs me: "Question
 * from sam" when the viewer is asked, "petra asked back" when the viewer
 * asked and now has to reply.
 */
export function needsMeMark(view: QuestionView, me: string | null): string {
  const q = view.question;
  if (q.state.state === "clarifying" && sameLogin(q.askedBy, me)) return `${answersFor(q.askedOf)} asked back`;
  return `Question from ${q.askedBy}`;
}

/**
 * One step of the exchange as one plain sentence: who, what, and what they
 * wrote or picked. `changed` is true for an answer that replaced an earlier
 * one.
 */
export function questionStepSentence(step: QuestionStep, choices: readonly string[], changed = false): string {
  if (step.kind === "answered") {
    const choice = step.choice != null ? choices[step.choice] : undefined;
    if (choice !== undefined) {
      const picked = changed ? `${step.by} changed the answer to “${choice}”` : `${step.by} answered “${choice}”`;
      return step.text ? `${picked}, with a note: “${step.text}”` : `${picked}.`;
    }
    return `${step.by} ${changed ? "changed the answer" : "answered"}: “${step.text ?? ""}”`;
  }
  let what: string;
  switch (step.kind) {
    case "asked":
      what = "asked this";
      break;
    case "askedBack":
      what = "asked back";
      break;
    case "clarified":
      what = "replied";
      break;
    case "context":
      what = "added context";
      break;
    case "withdrawn":
      what = "withdrew it";
      break;
  }
  const text = step.text?.trim();
  return text ? `${step.by} ${what}: “${text}”` : `${step.by} ${what}.`;
}
