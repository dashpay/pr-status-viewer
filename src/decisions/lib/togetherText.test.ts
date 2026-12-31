import { describe, expect, it } from "vitest";
// Core's own file, so the words below cannot drift from it.
import core from "../../../crates/decisions-core/src/together.rs?raw";
import type { TogetherState } from "../types";
import { people, TOGETHER_LABEL } from "./togetherText";

describe("the words of deciding together", () => {
  it("should be core's own for every state", () => {
    const labels = [...core.matchAll(/TogetherState::(\w+) => "([^"]+)"/g)].map(([, name, label]) => [
      (name.charAt(0).toLowerCase() + name.slice(1)) as TogetherState,
      label,
    ]);
    expect(Object.fromEntries(labels)).toEqual(TOGETHER_LABEL);
  });

  it("should call the viewer you", () => {
    expect(people(["sam"], "SAM")).toBe("you");
    expect(people(["sam", "ana", "bob"], "ana")).toBe("sam, you and bob");
    expect(people([], "ana")).toBe("nobody");
  });
});
