import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { DecisionsError } from "../api";
import { OPEN_STATUS_FILTER } from "../lib/text";
import { ROADMAP_AREA_KEY, ROADMAP_NEEDS_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { Goals } from "./Goals";

/** The goal cards, top to bottom, by their titles. */
const cards = () =>
  screen
    .getAllByRole("region")
    .filter((r) => r.classList.contains("gl-goal"))
    .map((r) => within(r).getByRole("heading", { level: 3 }).textContent);
const card = (name: string) => screen.getByRole("region", { name });
const group = (within_: HTMLElement, name: RegExp) => within(within_).getByRole("group", { name });
const chips = (goal: HTMLElement) => Array.from(group(goal, /^Done/).querySelectorAll<HTMLElement>(".gl-chip__ref")).map((c) => c.textContent);

async function open(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<Goals />, options);
  await waitFor(() => expect(rendered.decisions.getState().goals.loaded).toBe(true));
  await waitFor(() => expect(rendered.decisions.getState().decideFirst.loaded).toBe(true));
  return { ...rendered, user: userEvent.setup() };
}

describe("Goals", () => {
  it("should put the open decisions that free the most first, as the backend orders them", async () => {
    const { api } = await open();
    const first = screen.getByRole("region", { name: "Decide these first" });
    const wanted = (await api.list({ status: OPEN_STATUS_FILTER, order: "frees", limit: 3 })).items.map((v) => v.decision.id);
    expect(wanted).toHaveLength(3);
    expect(Array.from(first.querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow)).toEqual(wanted);
  });

  it("should show one card per category in the backend's order, and No category while it has open epics", async () => {
    await open();
    expect(cards()).toEqual(["Core platform", "PQAI", "Wallets", "No category"]);
    expect(screen.getByText("4 goals")).toBeInTheDocument();
    const loose = card("No category");
    expect(loose).toHaveTextContent("1 epic with no work listed yet");
    expect(within(group(loose, /^Left/)).getByRole("button", { name: "Epic: contract migrations" })).toBeInTheDocument();
  });

  it("should say a goal's areas, how complete it is with a meter, and that it is the viewer's", async () => {
    await open();
    const pqai = card("PQAI");
    expect(pqai).toHaveTextContent("Mobile, Platform");
    expect(pqai).toHaveTextContent("0 of 2 epics done · 3 of 8 items done");
    const meter = within(pqai).getByRole("meter", { name: "How complete PQAI is" });
    expect(meter).toHaveAttribute("aria-valuenow", "38");
    expect(meter).toHaveAttribute("aria-valuetext", "3 of 8 items done");
    expect(pqai).toHaveTextContent("38% of items done");
    // The viewer decides D-15, which is in the way of its first epic.
    expect(within(pqai).getByText("Yours")).toHaveAttribute("title", "You decide one of the open decisions in its way.");
    // Nobody's decision is in the way of Wallets: a question and an expectation are.
    expect(within(card("Wallets")).queryByText("Yours")).toBeNull();
    // Two of its three epics have nothing in them: they count in neither figure.
    expect(card("Core platform")).toHaveTextContent("0 of 3 epics done · 1 of 1 item done · 2 epics with no work listed yet");
  });

  it("should put what is done on one line, oldest first, and what is left epic by epic, as the backend sent them", async () => {
    const { decisions } = await open();
    const pqai = card("PQAI");
    const detail = decisions.getState().goals.view!.categories.find((c) => c.category.name === "pqai")!.detail!;
    expect(chips(pqai)).toEqual(detail.done.map((entry) => (entry.item.kind === "pullRequest" || entry.item.kind === "issue" ? `platform#${entry.item.number}` : null)));
    expect(chips(pqai)).toEqual(["platform#7101", "platform#6101", "platform#6140"]);
    // Each chip opens the issue or pull request on GitHub and says it in full.
    const signer = within(group(pqai, /^Done/)).getByRole("link", { name: /^pull request dashpay\/platform#6101, feat\(identity\): hybrid signer for identity keys, done/ });
    expect(signer).toHaveAttribute("href", "https://github.com/dashpay/platform/pull/6101");

    const left = group(pqai, /^Left/);
    const epics = Array.from(left.querySelectorAll<HTMLElement>(".gl-left__epic")).map((e) => e.textContent);
    expect(epics).toEqual(["Epic: post-quantum identity keys", "Segwit"]);
    expect(left).toHaveTextContent("platform#7102 Identity keys: wallet migration Open");
    // A pull request no app has reported yet, and a decision, which opens here.
    expect(left).toHaveTextContent("platform#6034 Not read yet");
    expect(within(left).getByRole("button", { name: "D-15" })).toBeInTheDocument();
  });

  it("should open a decision of a goal on its page, and back to Goals", async () => {
    const { app, user } = await open();
    await user.click(within(group(card("PQAI"), /^Left/)).getByRole("button", { name: "D-15" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-15", back: { kind: "goals" } });
  });

  it("should list what is in a goal's way on a press, as each record's own rows, and hide it again", async () => {
    const { user, decisions } = await open();
    const pqai = card("PQAI");
    const way = decisions.getState().goals.view!.categories.find((c) => c.category.name === "pqai")!.rollup.inTheWay;
    const decisionsButton = within(pqai).getByRole("button", { name: `Open decisions: ${way.decisions.length}` });
    expect(decisionsButton).toHaveAttribute("aria-expanded", "false");
    await user.click(decisionsButton);
    expect(decisionsButton).toHaveAttribute("aria-expanded", "true");
    // The list is named by the button that opened it.
    expect(within(pqai).getByRole("region", { name: `Open decisions: ${way.decisions.length}` })).toHaveClass("gl-way__rows");
    await waitFor(() =>
      expect(Array.from(pqai.querySelectorAll<HTMLElement>(".gl-way__rows [data-dl-row]")).map((r) => r.dataset.dlRow)).toEqual(way.decisions),
    );
    // A question is read and drawn as the Questions list draws it.
    await user.click(within(pqai).getByRole("button", { name: `Open questions: ${way.questions.length}` }));
    await waitFor(() => expect(pqai.querySelector(".gl-way__rows .qn-row")).not.toBeNull());
    expect(pqai.querySelectorAll(".gl-way__rows .dl-row:not(.qn-row)")).toHaveLength(0);
    await user.click(within(pqai).getByRole("button", { name: /^Open questions/ }));
    expect(pqai.querySelector(".gl-way__rows")).toBeNull();
    // A kind with nothing in the way is said, not offered.
    expect(card("No category")).toHaveTextContent("Nothing is in its way.");
  });

  it("should list a goal's epics as compact rows that open the epic", async () => {
    const { app, user } = await open();
    const pqai = card("PQAI");
    const rows = Array.from(group(pqai, /^Epics/).querySelectorAll<HTMLElement>("[data-dl-row]"));
    expect(rows.map((r) => r.dataset.dlRow)).toEqual(["R-1", "R-5"]);
    expect(rows[0]).toHaveTextContent("Milestone v5.2");
    expect(rows[0]).toHaveTextContent("Mobile, Platform · 2 of 5 done · 2 decisions in its way");
    const proofs = group(card("Core platform"), /^Epics/).querySelector<HTMLElement>("[data-dl-row='R-3']")!;
    expect(proofs).toHaveTextContent("no work listed yet");
    await user.click(rows[1]);
    expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-5", back: { kind: "goals" } });
  });

  it("should share the Roadmap's area, read only the goals in it, and remember it", async () => {
    localStorage.removeItem(ROADMAP_AREA_KEY);
    try {
      const { user, decisions } = await open();
      const area = screen.getByRole("combobox", { name: "Area" });
      expect(within(area).getAllByRole("option").map((o) => o.textContent)).toEqual(["All areas", "Mobile", "Platform", "Core"]);
      await user.selectOptions(area, "Mobile");
      await waitFor(() => expect(cards()).toEqual(["PQAI", "Wallets"]));
      expect(decisions.getState().roadmap.area).toBe("mobile");
      expect(localStorage.getItem(ROADMAP_AREA_KEY)).toBe("mobile");
      // Goals alone is showing: the Roadmap screen's list is not read for it.
      expect(decisions.getState().roadmap.loaded).toBe(false);

      cleanup();
      await open();
      expect(screen.getByRole("combobox", { name: "Area" })).toHaveValue("mobile");
      expect(cards()).toEqual(["PQAI", "Wallets"]);
    } finally {
      localStorage.removeItem(ROADMAP_AREA_KEY);
    }
  });

  it("should leave a screen that is not on view unread when the area changes", async () => {
    localStorage.removeItem(ROADMAP_AREA_KEY);
    try {
      const { decisions } = await open();
      cleanup();
      await decisions.getState().setRoadmapArea("core");
      // Goals is no longer showing: its view is emptied, not read again.
      expect(decisions.getState().goals.loading).toBe(false);
      expect(decisions.getState().goals.view).toBeNull();
      expect(decisions.getState().roadmap.loaded).toBe(false);
    } finally {
      localStorage.removeItem(ROADMAP_AREA_KEY);
    }
  });

  it("should say so when the decisions to take first could not be read, and still show the goals", async () => {
    const { api } = await open();
    cleanup();
    const list = api.list.bind(api);
    // An older service does not know the order yet.
    const refused = new DecisionsError({ code: "invalid_input", message: "unknown variant `frees`" });
    api.list = async (query) => (query.order === "frees" ? Promise.reject(refused) : list(query));
    await open({ api });
    const first = screen.getByRole("region", { name: "Decide these first" });
    expect(first).toHaveTextContent("They could not be read:");
    expect(cards()).toContain("PQAI");
  });

  it("should say in one line that it needs the team's service", async () => {
    await open({ mock: { state: "unreachable" } });
    expect(screen.getByRole("status")).toHaveTextContent(ROADMAP_NEEDS_SERVICE);
    expect(screen.queryByRole("region", { name: "Decide these first" })).toBeNull();
  });

  it("should show the same cards on a phone", async () => {
    await open({ appInfo: PHONE });
    expect(cards()).toEqual(["Core platform", "PQAI", "Wallets", "No category"]);
    expect(chips(card("PQAI"))).toHaveLength(3);
  });

  it("should read itself again when the roadmap changes", async () => {
    const { api, decisions } = await open();
    const before = decisions.getState().goals.view!;
    await api.joinEpic("R-7", { version: (await api.epic("R-7")).epic.version, item: { kind: "issue", repo: "dashpay/platform", number: 7199 }, move: false });
    await waitFor(() => expect(decisions.getState().goals.view).not.toBe(before));
    await waitFor(() => expect(card("Core platform")).toHaveTextContent("1 epic with no work listed yet"));
  });
});
