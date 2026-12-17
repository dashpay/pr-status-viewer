import { describe, expect, it } from "vitest";
import type { ExpectationView } from "../types";
import { EXPECTATION_SECTIONS, expectationSections, nestExpectations, sectionOf } from "./expectationList";

/** A view with just what the layout reads. */
function view(
  id: string,
  by: string,
  of: string | { team: string; answers: string },
  extra: { parent?: string; waitsOn?: string; subs?: string[] } = {},
): ExpectationView {
  return {
    expectation: {
      id,
      what: `What ${id} asks`,
      why: "",
      expectedBy: by,
      expectedOf: typeof of === "string" ? { kind: "person", login: of } : { kind: "team", ...of },
      due: "2027-01-15",
      firstDue: "2027-01-15",
      parent: extra.parent ?? null,
      project: null,
      about: [],
      state: { state: "agreed" },
      exchange: [],
      version: 1,
      createdAt: "2026-12-17T12:00:00Z",
      updatedAt: "2026-12-17T12:00:00Z",
    },
    standing: "onTrack",
    daysLate: null,
    waitsOn: extra.waitsOn ?? null,
    responseOverdue: false,
    criticalForMe: false,
    subExpectations: extra.subs ?? [],
    moves: [],
  };
}

const ids = (rows: { view: ExpectationView; depth: number }[]) => rows.map((r) => `${"  ".repeat(r.depth)}${r.view.expectation.id}`);

describe("the sections of the Expectations list", () => {
  it("should come in this order: waiting on you, you expect, expected of you, everyone else's", () => {
    expect(EXPECTATION_SECTIONS.map((s) => s.title)).toEqual(["Waiting on you", "You expect", "Expected of you", "Everyone else's"]);
  });

  it("should put a row in the first section that fits, without regard to letter case", () => {
    expect(sectionOf(view("E-1", "sam", "bruno", { waitsOn: "Sam" }), "sam")).toBe("waiting");
    // Waiting on the viewer wins over which side they are on.
    expect(sectionOf(view("E-2", "bruno", "sam", { waitsOn: "sam" }), "sam")).toBe("waiting");
    expect(sectionOf(view("E-3", "SAM", "bruno", { waitsOn: "bruno" }), "sam")).toBe("youExpect");
    expect(sectionOf(view("E-4", "bruno", "sam"), "sam")).toBe("ofYou");
    // A team's expectation is of whoever answers for it.
    expect(sectionOf(view("E-5", "bruno", { team: "mobile", answers: "sam" }), "sam")).toBe("ofYou");
    expect(sectionOf(view("E-6", "bruno", { team: "mobile", answers: "ana" }), "sam")).toBe("others");
    expect(sectionOf(view("E-7", "bruno", "ana", { waitsOn: "ana" }), "sam")).toBe("others");
    expect(sectionOf(view("E-8", "bruno", "ana"), null)).toBe("others");
  });

  it("should show each section only when it has rows, in the sections' order", () => {
    const views = [
      view("E-4", "bruno", "ana"),
      view("E-3", "bruno", "sam"),
      view("E-2", "sam", "bruno"),
    ];
    expect(expectationSections(views, "sam").map((s) => [s.title, ids(s.rows)])).toEqual([
      ["You expect", ["E-2"]],
      ["Expected of you", ["E-3"]],
      ["Everyone else's", ["E-4"]],
    ]);
    expect(expectationSections([], "sam")).toEqual([]);
  });
});

describe("where a sub-expectation sits", () => {
  it("should come right after the expectation it serves, one step in, when both are in the list", () => {
    // Newest first, as the backend lists them: the sub-expectations come before their parents.
    const rows = nestExpectations([
      view("E-5", "ana", "kim"),
      view("E-3", "bruno", "ana", { parent: "E-2" }),
      view("E-2", "sam", "bruno", { parent: "E-1", subs: ["E-3"] }),
      view("E-1", "kim", "sam", { subs: ["E-2"] }),
    ]);
    expect(ids(rows)).toEqual(["E-5", "E-1", "  E-2", "    E-3"]);
    expect(rows[2].parent?.expectation.id).toBe("E-1");
    expect(rows[3].parent?.expectation.id).toBe("E-2");
    expect(rows[0].parent).toBeNull();
  });

  it("should list the sub-expectations of one parent as the parent's view orders them, soonest date first", () => {
    const rows = nestExpectations([
      view("E-4", "bruno", "kim", { parent: "E-1" }),
      view("E-3", "bruno", "ana", { parent: "E-1" }),
      view("E-2", "bruno", "lee", { parent: "E-1" }),
      view("E-1", "sam", "bruno", { subs: ["E-3", "E-4", "E-2"] }),
    ]);
    expect(ids(rows)).toEqual(["E-1", "  E-3", "  E-4", "  E-2"]);
  });

  it("should keep a sub-expectation at the left edge when its parent is not in the same list", () => {
    const rows = nestExpectations([view("E-3", "bruno", "ana", { parent: "E-2" }), view("E-1", "sam", "bruno")]);
    expect(ids(rows)).toEqual(["E-3", "E-1"]);
    expect(rows[0].parent).toBeNull();
  });

  it("should nest within a section only: a parent in another section leaves the row where it was", () => {
    // Sam expects E-1 of bruno; bruno expects E-2 of ana for it; ana expects E-3 of kim for that.
    const sections = expectationSections(
      [
        view("E-3", "ana", "kim", { parent: "E-2" }),
        view("E-2", "bruno", "ana", { parent: "E-1", subs: ["E-3"] }),
        view("E-1", "sam", "bruno", { subs: ["E-2"] }),
      ],
      "sam",
    );
    expect(sections.map((s) => [s.title, ids(s.rows)])).toEqual([
      ["You expect", ["E-1"]],
      ["Everyone else's", ["E-2", "  E-3"]],
    ]);
  });

  it("should list every row even when parents point at each other", () => {
    const rows = nestExpectations([view("E-2", "sam", "bruno", { parent: "E-1" }), view("E-1", "sam", "bruno", { parent: "E-2" })]);
    expect(rows.map((r) => r.view.expectation.id).sort()).toEqual(["E-1", "E-2"]);
    expect(rows[0].depth).toBe(0);
  });
});
