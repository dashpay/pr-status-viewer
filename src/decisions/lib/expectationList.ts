// How the Expectations list is laid out: which section a row belongs to,
// and where a sub-expectation sits. A sub-expectation is listed right after
// the expectation it serves, one step further in, when both are in the same
// section (as stacked pull requests are, `src/lib/stack.ts`). When its parent
// is in another section, or not in the list, it keeps its own place at the
// left edge, so nesting never hides a row.
//
// Nothing here decides a rule: whose answer one waits on is the backend's
// `waitsOn`, and the parent is the record's own `parent`.

import type { ExpectationView } from "../types";
import { answersFor } from "./expectationText";
import { sameLogin } from "./text";

export type ExpectationSectionKey = "waiting" | "youExpect" | "ofYou" | "others";

/** The sections, in the order they are shown. */
export const EXPECTATION_SECTIONS: readonly { key: ExpectationSectionKey; title: string }[] = [
  { key: "waiting", title: "Waiting on you" },
  { key: "youExpect", title: "You expect" },
  { key: "ofYou", title: "Expected of you" },
  { key: "others", title: "Everyone else's" },
];

/** One row and where it sits. */
export interface PlacedExpectation {
  view: ExpectationView;
  /** How many of its ancestors are listed above it in the same section: 0 at the left edge. */
  depth: number;
  /** The expectation it serves, when that one is listed above it in the same section. */
  parent: ExpectationView | null;
}

export interface ExpectationSection {
  key: ExpectationSectionKey;
  title: string;
  rows: PlacedExpectation[];
}

/** The section a row belongs to: the first that fits, in the sections' order. */
export function sectionOf(view: ExpectationView, me: string | null): ExpectationSectionKey {
  if (sameLogin(view.waitsOn, me)) return "waiting";
  if (sameLogin(view.expectation.expectedBy, me)) return "youExpect";
  if (sameLogin(answersFor(view.expectation.expectedOf), me)) return "ofYou";
  return "others";
}

/**
 * Orders rows so each sub-expectation whose parent is in `views` comes right
 * after the parent (and after the parent's earlier sub-expectations and
 * theirs). Sub-expectations of one parent come in the order the parent's
 * view lists them, soonest date first; everything else keeps its order.
 */
export function nestExpectations(views: readonly ExpectationView[]): PlacedExpectation[] {
  const index = new Map<string, number>();
  views.forEach((v, i) => {
    if (!index.has(v.expectation.id)) index.set(v.expectation.id, i);
  });
  // The listed parent of each row, by row index; -1 when it has none here.
  const parent = views.map((v, i) => {
    const p = v.expectation.parent == null ? undefined : index.get(v.expectation.parent);
    return p == null || p === i ? -1 : p;
  });
  // A chain of parents never loops in a register; cut one here all the same,
  // at its first row, so every row is listed.
  for (let start = 0; start < views.length; start++) {
    const onChain = new Set<number>();
    let at = start;
    while (at !== -1 && !onChain.has(at)) {
      onChain.add(at);
      at = parent[at];
    }
    if (at === -1) continue;
    let first = at;
    for (let c = parent[at]; c !== at; c = parent[c]) first = Math.min(first, c);
    parent[first] = -1;
  }

  const children = views.map((): number[] => []);
  parent.forEach((p, i) => {
    if (p !== -1) children[p].push(i);
  });
  children.forEach((list, p) => {
    const order = views[p].subExpectations;
    const rank = (i: number) => {
      const at = order.indexOf(views[i].expectation.id);
      return at === -1 ? order.length + i : at;
    };
    list.sort((a, b) => rank(a) - rank(b));
  });

  const rows: PlacedExpectation[] = [];
  const place = (i: number, depth: number) => {
    rows.push({ view: views[i], depth, parent: depth > 0 ? views[parent[i]] : null });
    for (const c of children[i]) place(c, depth + 1);
  };
  parent.forEach((p, i) => {
    if (p === -1) place(i, 0);
  });
  return rows;
}

/** The list as sections, each only when it has rows, with sub-expectations nested within their section. */
export function expectationSections(views: readonly ExpectationView[], me: string | null): ExpectationSection[] {
  return EXPECTATION_SECTIONS.map(({ key, title }) => ({
    key,
    title,
    rows: nestExpectations(views.filter((v) => sectionOf(v, me) === key)),
  })).filter((section) => section.rows.length > 0);
}
