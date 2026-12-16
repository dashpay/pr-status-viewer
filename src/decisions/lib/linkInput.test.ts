import { describe, expect, it } from "vitest";
import { parseLinkInput } from "./linkInput";

describe("parseLinkInput", () => {
  it("should read owner/name#123 as the kind chosen", () => {
    expect(parseLinkInput("pullRequest", "dashpay/platform#6022")).toEqual({ kind: "pullRequest", repo: "dashpay/platform", number: 6022, observed: null });
    expect(parseLinkInput("issue", " dashpay/platform#12 ")).toEqual({ kind: "issue", repo: "dashpay/platform", number: 12 });
    expect(parseLinkInput("epic", "dashpay/platform#7005", { release: true, nextStep: false })).toEqual({
      kind: "epic",
      repo: "dashpay/platform",
      number: 7005,
      release: true,
      nextStep: false,
    });
  });

  it("should let a github.com link say whether it is a pull request or an issue", () => {
    expect(parseLinkInput("issue", "https://github.com/dashpay/platform/pull/6022/files")).toMatchObject({ kind: "pullRequest", number: 6022 });
    expect(parseLinkInput("pullRequest", "github.com/dashpay/platform/issues/5")).toMatchObject({ kind: "issue", number: 5 });
  });

  it("should read thread and decision ids", () => {
    expect(parseLinkInput("thread", "thr_8f2c")).toEqual({ kind: "thread", thread: "thr_8f2c" });
    expect(parseLinkInput("decision", "d-12")).toEqual({ kind: "decision", decision: "D-12" });
  });

  it("should say what is wrong otherwise", () => {
    expect(parseLinkInput("pullRequest", "")).toMatch(/^Enter what to link/);
    expect(parseLinkInput("pullRequest", "platform 6022")).toBe("Use owner/name#123 or a github.com link.");
    expect(parseLinkInput("pullRequest", "dashpay/platform#0")).toBe("Numbers start at 1.");
    expect(parseLinkInput("thread", "has space")).toBe("A thread id has no spaces or slashes.");
    expect(parseLinkInput("decision", "D-012")).toBe("A decision id looks like D-12.");
  });
});
