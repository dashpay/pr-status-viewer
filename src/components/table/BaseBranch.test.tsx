// A PR into a branch other than its repository's default is a little greyed
// out, and says which branch in words. The mock's default branch is
// v5.1-dev; dashpay/platform #5750 merges into #5749's head branch.

import { describe, expect, it } from "vitest";
import { render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMockApi } from "../../mock/mockApi";
import { createAppStore, StoreProvider } from "../../state/store";
import { PrTable } from "./PrTable";

async function setup() {
  const api = createMockApi({ latencyMs: 0 });
  const store = createAppStore(api);
  await store.getState().init();
  render(
    <StoreProvider store={store}>
      <PrTable />
    </StoreProvider>,
  );
  return { store };
}

const P = "dashpay/platform#";
const row = (id: string) =>
  [...document.querySelectorAll<HTMLElement>("[data-pr-row]")].find((r) => r.dataset.prRow === id) as HTMLElement;
const subLine = (id: string) => row(id).querySelector(".pr-row__sub") as HTMLElement;

describe("Base branch", () => {
  it("greys out a PR into another branch and names the branch on its second line", async () => {
    await setup();
    expect(row(`${P}5750`)).toHaveClass("off-default");
    expect(subLine(`${P}5750`)).toHaveTextContent(/^#5750 · into feat\/random-document-properties · /);
  });

  it("leaves a PR into the default branch alone", async () => {
    await setup();
    for (const id of [`${P}5749`, `${P}6033`]) {
      expect(row(id)).not.toHaveClass("off-default");
      expect(subLine(id)).not.toHaveTextContent("into ");
    }
  });

  it("says where it merges in the detail", async () => {
    await setup();
    await userEvent.click(row(`${P}5750`));
    const detail = document.getElementById("pr-detail-dashpay-platform-5750") as HTMLElement;
    expect(detail).toHaveTextContent("Merges into" + "feat/random-document-properties, not the default branch (v5.1-dev)");
    // Open, the row is shown in full; the class stays and the CSS undoes the fade.
    expect(row(`${P}5750`)).toHaveClass("off-default", "expanded");
  });
});
