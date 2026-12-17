import { describe, expect, it } from "vitest";
// Core's own files, so the words below cannot drift from them.
import coreMod from "../../../crates/decisions-core/src/question/mod.rs?raw";
import coreMoves from "../../../crates/decisions-core/src/question/moves.rs?raw";
import type { Question, QuestionStep, QuestionView } from "../types";
import {
  CHANGE_ANSWER_LABEL,
  QUESTION_MOVE_LABEL,
  QUESTION_STATE_LABEL,
  answerLine,
  askedText,
  needsMeMark,
  questionMoveLabel,
  questionStepSentence,
  questionWaitsOnText,
  shortAnswer,
} from "./questionText";

/** The arms of a `label` function in core: `Type::Variant => "words"`, by the variant in camelCase. */
function coreLabels(source: string, type: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of source.matchAll(new RegExp(`${type}::(\\w+)(?: \\{ \\.\\. \\})? => "([^"]*)"`, "g"))) {
    found[m[1].charAt(0).toLowerCase() + m[1].slice(1)] = m[2];
  }
  return found;
}

const base: Question = {
  id: "Q-3",
  question: "Are we using ML-DSA-44 for voting keys?",
  context: "",
  askedBy: "sam",
  askedOf: { kind: "team", team: "crypto", answers: "petra" },
  choices: ["Yes", "No"],
  project: null,
  blocks: [],
  threads: [],
  state: { state: "asked" },
  exchange: [],
  answers: 0,
  told: null,
  version: 1,
  createdAt: "2026-12-17T12:00:00Z",
  updatedAt: "2026-12-17T12:00:00Z",
};
const answered = (choice: number | null, text: string | null): Question => ({
  ...base,
  state: { state: "answered", answer: { choice, text, by: "petra", at: "2026-12-18T12:00:00Z" } },
  answers: 1,
});
const view = (question: Question, waitsOn: string | null): QuestionView => ({ question, waitsOn, responseOverdue: false, needsMe: false, moves: [] });

describe("core's words", () => {
  it("should name each state exactly as State::label does", () => {
    // `State` is the first enum with a `label` in core's question module.
    const labels = coreLabels(coreMod.slice(0, coreMod.indexOf("pub fn in_words")), "State");
    expect({ ...labels, answered: labels.answered }).toEqual({ asked: "Asked", clarifying: "Asked back", answered: "Answered", withdrawn: "Withdrawn" });
    expect(QUESTION_STATE_LABEL).toEqual({ asked: labels.asked, clarifying: labels.clarifying, answered: labels.answered, withdrawn: labels.withdrawn });
  });

  it("should name each move exactly as MoveKind::label does, and a changed answer as core does", () => {
    expect(coreLabels(coreMoves, "MoveKind")).toEqual(QUESTION_MOVE_LABEL);
    expect(Object.values(QUESTION_MOVE_LABEL)).toEqual(["Answer", "Ask back", "Reply", "Add context", "Withdraw"]);
    expect(coreMoves).toContain(`pub const CHANGE_ANSWER_LABEL: &str = "${CHANGE_ANSWER_LABEL}";`);
    expect(questionMoveLabel("answer", { state: "asked" })).toBe("Answer");
    expect(questionMoveLabel("answer", answered(0, null).state)).toBe("Change the answer");
    expect(questionMoveLabel("withdraw", answered(0, null).state)).toBe("Withdraw");
  });
});

describe("words for a question", () => {
  it("should say who asked whom, and say you for the viewer", () => {
    expect(askedText(base)).toBe("sam asked the crypto team (petra)");
    expect(askedText(base, "SAM")).toBe("You asked the crypto team (petra)");
    expect(askedText(base, "petra")).toBe("sam asked the crypto team (you)");
    expect(askedText({ askedBy: "bruno", askedOf: { kind: "person", login: "Sam" } }, "sam")).toBe("bruno asked you");
  });

  it("should write an answer as its choice, its words, or the choice with its note", () => {
    expect(answerLine({ choice: 0, text: null }, base.choices)).toBe("Yes");
    expect(answerLine({ choice: 1, text: "Falcon is smaller." }, base.choices)).toBe("No: Falcon is smaller.");
    expect(answerLine({ choice: null, text: "Only for masternodes." }, base.choices)).toBe("Only for masternodes.");
    // A choice the question does not have names nothing.
    expect(answerLine({ choice: 9, text: "A note." }, base.choices)).toBe("A note.");
  });

  it("should cut a long answer to fit a row, and have none while it is not answered", () => {
    expect(shortAnswer(base)).toBeNull();
    expect(shortAnswer(answered(0, null))).toBe("Yes");
    const long = shortAnswer(answered(null, `It depends on the key:\n${"word ".repeat(40)}`), 40)!;
    expect([...long]).toHaveLength(40);
    expect(long.startsWith("It depends on the key: word")).toBe(true);
    expect(long.endsWith("…")).toBe(true);
  });

  it("should say whose answer it waits on", () => {
    expect(questionWaitsOnText({ waitsOn: "petra" }, "sam")).toBe("Waits on petra");
    expect(questionWaitsOnText({ waitsOn: "Petra" }, "petra")).toBe("Waits on you");
    expect(questionWaitsOnText({ waitsOn: null }, "sam")).toBeNull();
  });

  it("should mark a question on Needs me with whom it is from, or who asked back", () => {
    expect(needsMeMark(view(base, "petra"), "petra")).toBe("Question from sam");
    expect(needsMeMark(view({ ...base, state: { state: "clarifying" } }, "sam"), "sam")).toBe("petra asked back");
  });

  it("should write each step of the exchange as one plain sentence", () => {
    const step = (extra: Partial<QuestionStep>): QuestionStep => ({ kind: "asked", by: "sam", at: "2026-12-17T12:00:00Z", choice: null, text: null, ...extra });
    const say = (extra: Partial<QuestionStep>, changed = false) => questionStepSentence(step(extra), base.choices, changed);
    expect(say({})).toBe("sam asked this.");
    expect(say({ kind: "askedBack", by: "petra", text: "Which keys?" })).toBe("petra asked back: “Which keys?”");
    expect(say({ kind: "clarified", text: "Only voting." })).toBe("sam replied: “Only voting.”");
    expect(say({ kind: "context", text: "The audit starts on Monday." })).toBe("sam added context: “The audit starts on Monday.”");
    expect(say({ kind: "answered", by: "petra", choice: 0 })).toBe("petra answered “Yes”.");
    expect(say({ kind: "answered", by: "petra", choice: 1, text: "Falcon is smaller." })).toBe("petra answered “No”, with a note: “Falcon is smaller.”");
    expect(say({ kind: "answered", by: "petra", text: "Only for masternodes." })).toBe("petra answered: “Only for masternodes.”");
    expect(say({ kind: "answered", by: "petra", choice: 1 }, true)).toBe("petra changed the answer to “No”.");
    expect(say({ kind: "answered", by: "petra", text: "It is Falcon." }, true)).toBe("petra changed the answer: “It is Falcon.”");
    expect(say({ kind: "withdrawn" })).toBe("sam withdrew it.");
    expect(say({ kind: "withdrawn", text: "Found it." })).toBe("sam withdrew it: “Found it.”");
  });
});
