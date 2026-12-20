import { describe, expect, it } from "vitest";
import { intoText, mergesIntoText, offDefaultBase } from "./base";

describe("offDefaultBase", () => {
  it("is null for a PR into the default branch", () => {
    expect(offDefaultBase({ baseBranch: "v5.2-dev", defaultBranch: "v5.2-dev" })).toBeNull();
  });
  it("names any other base branch", () => {
    expect(offDefaultBase({ baseBranch: "feat/random-token-amounts", defaultBranch: "v5.2-dev" })).toBe(
      "feat/random-token-amounts",
    );
    expect(offDefaultBase({ baseBranch: "v5.1-dev", defaultBranch: "v5.2-dev" })).toBe("v5.1-dev");
  });
  it("is null when either branch is not known", () => {
    expect(offDefaultBase({ baseBranch: "feat/x", defaultBranch: null })).toBeNull();
    expect(offDefaultBase({ baseBranch: "", defaultBranch: "v5.2-dev" })).toBeNull();
    // A snapshot captured before the field existed.
    expect(offDefaultBase({ baseBranch: "feat/x" } as never)).toBeNull();
  });
});

describe("texts", () => {
  it("say where the PR merges", () => {
    expect(intoText("feat/x")).toBe("into feat/x");
    expect(mergesIntoText({ baseBranch: "v5.2-dev", defaultBranch: "v5.2-dev" })).toBe("v5.2-dev, the default branch");
    expect(mergesIntoText({ baseBranch: "feat/x", defaultBranch: "v5.2-dev" })).toBe(
      "feat/x, not the default branch (v5.2-dev)",
    );
    expect(mergesIntoText({ baseBranch: "feat/x", defaultBranch: null })).toBe("feat/x");
  });
});
