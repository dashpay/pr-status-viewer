import { describe, expect, it } from "vitest";
import { createLazyMockDecisionsApi, MOCK_APP_FEATURES } from "./backend";
import { createMockDecisionsApi } from "./mock/mockApi";
import type { DecisionsChange } from "./types";

describe("the mock as the app's backend, loaded on first use", () => {
  it("should say at once exactly what the mock itself says of its kind and what it offers", () => {
    const mock = createMockDecisionsApi({ latencyMs: 0, mode: "app" });
    const lazy = createLazyMockDecisionsApi({ latencyMs: 0 });
    expect(lazy.kind).toBe(mock.kind);
    expect(lazy.features).toEqual(mock.features);
    expect(MOCK_APP_FEATURES).toEqual(mock.features);
    expect(lazy.signInUrl).toBe(mock.signInUrl);
  });

  it("should be handed on by a promise as it is, without loading anything", async () => {
    const lazy = createLazyMockDecisionsApi({ latencyMs: 0 });
    expect(await Promise.resolve(lazy)).toBe(lazy);
  });

  it("should answer every call as the mock does", async () => {
    const now = Date.UTC(2026, 11, 17, 12);
    const mock = createMockDecisionsApi({ latencyMs: 0, mode: "app", now });
    const lazy = createLazyMockDecisionsApi({ latencyMs: 0, now });
    expect(await lazy.whoAmI()).toEqual(await mock.whoAmI());
    expect(await lazy.needsMe()).toEqual(await mock.needsMe());
    expect(await lazy.connection()).toEqual(await mock.connection());
    expect(await lazy.roadmap({})).toEqual(await mock.roadmap({}));
    // A refusal is the mock's own.
    await expect(lazy.read("D-9999")).rejects.toMatchObject({ code: "not_found" });
  });

  it("should hand on change events, and start in the state it was asked for", async () => {
    const lazy = createLazyMockDecisionsApi({ latencyMs: 0 });
    const seen: DecisionsChange[] = [];
    const stop = await lazy.onChange((change) => seen.push(change));
    await lazy.putCategory("tools", { title: "Tools" });
    expect(seen.map((change) => change.subject)).toEqual(["roadmap"]);
    stop();
    await lazy.putCategory("tools", { title: "Tooling" });
    expect(seen).toHaveLength(1);

    const signedOut = createLazyMockDecisionsApi({ latencyMs: 0, state: "signedOut" });
    expect((await signedOut.connection()).state).toBe("signedOut");
  });
});
