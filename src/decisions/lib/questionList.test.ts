import { describe, expect, it } from "vitest";
import type { Question, QuestionView } from "../types";
import { QUESTION_SECTIONS, questionSectionOf, questionSections } from "./questionList";

function view(id: string, askedBy: string, of: string, waitsOn: string | null): QuestionView {
  const question: Question = {
    id,
    question: "Is it ready?",
    context: "",
    askedBy,
    askedOf: { kind: "person", login: of },
    choices: [],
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
  return { question, waitsOn, responseOverdue: false, needsMe: false, moves: [] };
}

describe("the sections of the Questions list", () => {
  it("should name them in the order they are shown", () => {
    expect(QUESTION_SECTIONS.map((s) => s.title)).toEqual(["Waiting on you", "You asked", "Everyone else's"]);
  });

  it("should put a row in the first section that fits", () => {
    // It waits on the viewer, whoever asked.
    expect(questionSectionOf(view("Q-1", "ana", "sam", "sam"), "Sam")).toBe("waiting");
    // The viewer asked, and it was asked back: it waits on them, which comes first.
    expect(questionSectionOf(view("Q-2", "sam", "ana", "sam"), "sam")).toBe("waiting");
    expect(questionSectionOf(view("Q-3", "sam", "ana", "ana"), "sam")).toBe("youAsked");
    // Answered by the viewer: it waits on nobody and they did not ask it.
    expect(questionSectionOf(view("Q-4", "ana", "sam", null), "sam")).toBe("others");
    expect(questionSectionOf(view("Q-5", "ana", "bob", "bob"), "sam")).toBe("others");
    expect(questionSectionOf(view("Q-6", "ana", "bob", "bob"), null)).toBe("others");
  });

  it("should show each section only when it has rows, in the backend's order", () => {
    const rows = [view("Q-5", "ana", "bob", "bob"), view("Q-3", "sam", "ana", "ana"), view("Q-2", "bob", "ana", "ana"), view("Q-1", "sam", "bob", "bob")];
    expect(questionSections(rows, "sam").map((s) => [s.title, s.rows.map((r) => r.question.id)])).toEqual([
      ["You asked", ["Q-3", "Q-1"]],
      ["Everyone else's", ["Q-5", "Q-2"]],
    ]);
    expect(questionSections([], "sam")).toEqual([]);
  });
});
