// How the Questions list is laid out: which section a row belongs to.
//
// Nothing here decides a rule: whose answer a question waits on is the
// backend's `waitsOn`.

import type { QuestionView } from "../types";
import { sameLogin } from "./text";

export type QuestionSectionKey = "waiting" | "youAsked" | "others";

/** The sections, in the order they are shown. */
export const QUESTION_SECTIONS: readonly { key: QuestionSectionKey; title: string }[] = [
  { key: "waiting", title: "Waiting on you" },
  { key: "youAsked", title: "You asked" },
  { key: "others", title: "Everyone else's" },
];

export interface QuestionSection {
  key: QuestionSectionKey;
  title: string;
  rows: QuestionView[];
}

/** The section a row belongs to: the first that fits, in the sections' order. */
export function questionSectionOf(view: QuestionView, me: string | null): QuestionSectionKey {
  if (sameLogin(view.waitsOn, me)) return "waiting";
  if (sameLogin(view.question.askedBy, me)) return "youAsked";
  return "others";
}

/** The list as sections, each only when it has rows. Rows keep the backend's order, newest first. */
export function questionSections(views: readonly QuestionView[], me: string | null): QuestionSection[] {
  return QUESTION_SECTIONS.map(({ key, title }) => ({
    key,
    title,
    rows: views.filter((v) => questionSectionOf(v, me) === key),
  })).filter((section) => section.rows.length > 0);
}
