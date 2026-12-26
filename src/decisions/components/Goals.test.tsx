import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { VERSIONS_NOT_SENT } from "../lib/goalText";
import { ROADMAP_AREA_KEY, ROADMAP_NEEDS_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import type { ReadRoadmapQuery } from "../types";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { Goals } from "./Goals";

/** The version sections, top to bottom, by their headings. */
const versions = () =>
  screen
    .getAllByRole("region")
    .filter((r) => r.classList.contains("gl-version"))
    .map((r) => within(r).getByRole("heading", { level: 3 }).textContent);
const version = (name: string) => screen.getByRole("region", { name });
/** The epics of a version, top to bottom, by their ids. */
const epicsOf = (section: HTMLElement) => Array.from(section.querySelectorAll<HTMLElement>("[data-dl-row]")).map((r) => r.dataset.dlRow);
const line = (id: string) => document.querySelector<HTMLElement>(`[data-dl-row='${id}']`)!;
const part = (within_: HTMLElement, name: RegExp) => within(within_).getByRole("group", { name });
/** The tasks of a part as they are shown: a link says more to a screen reader than it shows. */
const refs = (group: HTMLElement) =>
  Array.from(group.querySelectorAll<HTMLElement>(".gl-task__ref")).map((r) => (r.querySelector("[aria-hidden]") ?? r).textContent);

async function open(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <Goals />
      <DecisionsDialogs />
    </>,
    options,
  );
  await waitFor(() => expect(rendered.decisions.getState().goals.loaded).toBe(true));
  return { ...rendered, user: userEvent.setup() };
}

/** An opened epic's tasks: the region its line names. */
async function tasksOf(user: ReturnType<typeof userEvent.setup>, id: string) {
  await user.click(line(id));
  expect(line(id)).toHaveAttribute("aria-expanded", "true");
  const tasks = document.getElementById(line(id).getAttribute("aria-controls")!)!;
  await waitFor(() => expect(tasks.querySelector(".gl-tasks__note")).toBeNull());
  return tasks;
}

describe("Goals", () => {
  it("should show one section per version in the backend's order, and the epics with none last", async () => {
    const { decisions } = await open();
    const sent = decisions.getState().goals.view!.releases!;
    expect(versions()).toEqual(sent.map((release) => release.release ?? "No version yet"));
    // Those with an open epic by their numbers, then the finished one, then the epics with no version.
    expect(versions()).toEqual(["Platform v5.1", "Platform v5.2", "Platform v5.3", "Platform v6.0", "Platform v5.0", "No version yet"]);
    expect(screen.getByText("5 versions")).toBeInTheDocument();
    // Each section lists its epics as the backend named them.
    for (const release of sent) expect(epicsOf(version(release.release ?? "No version yet"))).toEqual(release.epics);
    expect(epicsOf(version("Platform v5.2"))).toEqual(["R-1", "R-2"]);
  });

  it("should say how far a version has got and how many of its epics are done", async () => {
    const { decisions } = await open();
    const sent = decisions.getState().goals.view!.releases!.find((release) => release.release === "Platform v5.2")!;
    const head = version("Platform v5.2").querySelector(".gl-version__head")!;
    // One epic at 100% and one at 40%: each weighs the same.
    expect(sent.percent).toBe(70);
    expect(head).toHaveTextContent("70% done");
    expect(head).toHaveTextContent("0 of 2 epics done");
    expect(version("Platform v5.0").querySelector(".gl-version__head")).toHaveTextContent("100% done");
    expect(version("Platform v5.0").querySelector(".gl-version__head")).toHaveTextContent("1 of 1 epic done");
  });

  it("should say how far each epic has got in words, with a meter, and nothing else unless something is in its way", async () => {
    await open();
    // Two of its five items are done; a decision of the viewer's is in its way.
    const keys = line("R-1");
    expect(keys).toHaveTextContent("Epic: post-quantum identity keys");
    expect(keys).toHaveTextContent("40% done · 3 left");
    expect(keys.querySelector<HTMLElement>(".gl-epic__meter .fill")!.style.width).toBe("40%");
    expect(keys.querySelector(".gl-epic__way")).toHaveTextContent(/decisions?.* in its way$/);
    // Its one item is done, and nobody closed it yet: still open, and nothing is left.
    expect(line("R-2")).toHaveTextContent("100% done");
    expect(within(line("R-2")).queryByText("Done")).toBeNull();
    // Nothing belongs to it yet: no share and no meter. Nothing is in its way, so nothing is said of that.
    expect(line("R-3")).toHaveTextContent("No work listed yet");
    expect(line("R-3").querySelector(".gl-epic__meter")).toBeNull();
    expect(line("R-3").querySelector(".gl-epic__way")).toBeNull();
    // A person marked it done: it says so in words beside its share.
    expect(within(line("R-4")).getByText("Done")).toBeInTheDocument();
    expect(line("R-4")).toHaveTextContent("100% done");
    // A dropped item counts in neither figure: one of the two that count is done.
    expect(line("R-5")).toHaveTextContent("50% done · 1 left");
  });

  it("should show an epic's tasks on a press, as the backend ordered them, and hide them again", async () => {
    const { user, decisions } = await open();
    expect(line("R-1")).toHaveAttribute("aria-expanded", "false");
    expect(document.querySelector(".gl-tasks")).toBeNull();
    const tasks = await tasksOf(user, "R-1");
    // The tasks are named by the line that opened them.
    expect(screen.getByRole("region", { name: /^Epic: post-quantum identity keys/ })).toBe(tasks);
    const sent = decisions.getState().epics["R-1"].tasks!;
    expect(refs(tasks)).toEqual(sent.map((task) => (task.item.kind === "issue" || task.item.kind === "pullRequest" ? `platform#${task.item.number}` : task.item.kind === "decision" ? task.item.decision : "")));
    // What is left first, then what is done.
    expect(refs(part(tasks, /^Left 3$/))).toEqual(["platform#7102", "D-15", "platform#6034"]);
    expect(refs(part(tasks, /^Done 2$/))).toEqual(["platform#7101", "platform#6101"]);
    expect(part(tasks, /^Left/)).toHaveTextContent("platform#7102 Identity keys: wallet migration Open");
    expect(part(tasks, /^Left/)).toHaveTextContent("platform#6034 Not read yet");
    expect(part(tasks, /^Done/)).toHaveTextContent(/platform#6101 feat\(identity\): hybrid signer for identity keys Done \S/);
    // An issue or a pull request opens on GitHub, and says in full what it is.
    const signer = within(tasks).getByRole("link", { name: /^pull request dashpay\/platform#6101, feat\(identity\): hybrid signer for identity keys/ });
    expect(signer).toHaveAttribute("href", "https://github.com/dashpay/platform/pull/6101");

    await user.click(line("R-1"));
    expect(line("R-1")).toHaveAttribute("aria-expanded", "false");
    expect(document.querySelector(".gl-tasks")).toBeNull();
  });

  it("should list what was dropped last, and say so when nothing belongs to an epic", async () => {
    const { user } = await open();
    const segwit = await tasksOf(user, "R-5");
    expect(Array.from(segwit.querySelectorAll(".gl-part__title")).map((t) => t.textContent)).toEqual(["Left 1", "Done 1", "Dropped 1"]);
    expect(part(segwit, /^Dropped/)).toHaveTextContent("platform#7131 Segwit: fee rules for witness data Dropped");
    await user.click(line("R-3"));
    const proofs = document.getElementById(line("R-3").getAttribute("aria-controls")!)!;
    await waitFor(() => expect(proofs).toHaveTextContent("No work listed yet"));
    expect(proofs.querySelector(".gl-part")).toBeNull();
  });

  it("should open a decision among an epic's tasks on its page, and the epic on its own, both back to Goals", async () => {
    const { app, user } = await open();
    const tasks = await tasksOf(user, "R-1");
    await user.click(within(tasks).getByRole("button", { name: /^decision D-15/ }));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-15", back: { kind: "goals" } });
    await user.click(within(tasks).getByRole("button", { name: "Open epic" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "epic", id: "R-1", back: { kind: "goals" } });
  });

  it("should set an epic's version from its tasks, and move it to that version", async () => {
    const { user, decisions, api } = await open();
    expect(epicsOf(version("No version yet"))).toContain("R-5");
    const tasks = await tasksOf(user, "R-5");
    await user.click(within(tasks).getByRole("button", { name: "Set version" }));
    const dialog = screen.getByRole("dialog", { name: "Version of R-5" });
    const field = within(dialog).getByRole("combobox", { name: /^Version/ });
    // The versions other epics are planned for are offered.
    expect(Array.from(dialog.querySelectorAll("datalist option")).map((o) => o.getAttribute("value"))).toContain("Platform v5.2");
    await user.type(field, "Core v24");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(versions()).toContain("Core v24"));
    expect(epicsOf(version("Core v24"))).toEqual(["R-5"]);
    expect(epicsOf(version("No version yet"))).not.toContain("R-5");
    // The viewer set it by hand: it is held.
    const saved = (await api.epic("R-5")).epic;
    expect(saved.release).toBe("Core v24");
    expect(saved.held.release).toBe(true);
    expect(decisions.getState().goals.view!.releases!.map((release) => release.release)).toContain("Core v24");
  });

  it("should say where a guessed version came from, and offer to change it", async () => {
    const { user } = await open();
    const tasks = await tasksOf(user, "R-1");
    expect(tasks).toHaveTextContent("Platform v5.2 (from the milestone of its GitHub issue)");
    expect(within(tasks).getByRole("button", { name: "Change version" })).toBeInTheDocument();
  });

  it("should lay out only the epics of the category chosen, and keep every category to choose from", async () => {
    const { user, decisions, api } = await open();
    const asked: ReadRoadmapQuery[] = [];
    const read = api.roadmap.bind(api);
    api.roadmap = (query) => {
      asked.push(query);
      return read(query);
    };
    const category = screen.getByRole("combobox", { name: "Category" });
    expect(within(category).getAllByRole("option").map((o) => o.textContent)).toEqual(["All categories", "Core platform", "PQAI", "Wallets"]);
    await user.selectOptions(category, "PQAI");
    await waitFor(() => expect(versions()).toEqual(["Platform v5.2", "No version yet"]));
    expect(decisions.getState().goals.category).toBe("pqai");
    expect(asked[asked.length - 1]).toEqual({ show: "all", releases: true, category: "pqai" });
    expect(epicsOf(version("Platform v5.2"))).toEqual(["R-1"]);
    expect(epicsOf(version("No version yet"))).toEqual(["R-5"]);
    // The figures are the category's own: its one epic of the version is at 40%.
    expect(version("Platform v5.2").querySelector(".gl-version__head")).toHaveTextContent("40% done");
    expect(within(category).getAllByRole("option")).toHaveLength(4);
    await user.selectOptions(category, "All categories");
    await waitFor(() => expect(versions()).toHaveLength(6));
  });

  it("should share the Roadmap's area, read only the epics in it, and remember it", async () => {
    localStorage.removeItem(ROADMAP_AREA_KEY);
    try {
      const { user, decisions } = await open();
      const area = screen.getByRole("combobox", { name: "Area" });
      expect(within(area).getAllByRole("option").map((o) => o.textContent)).toEqual(["All areas", "Mobile", "Platform", "Core"]);
      await user.selectOptions(area, "Mobile");
      await waitFor(() => expect(versions()).toEqual(["Platform v5.2", "Platform v5.3"]));
      expect(decisions.getState().roadmap.area).toBe("mobile");
      expect(localStorage.getItem(ROADMAP_AREA_KEY)).toBe("mobile");
      // Goals alone is showing: the Roadmap screen's list is not read for it.
      expect(decisions.getState().roadmap.loaded).toBe(false);

      cleanup();
      await open();
      expect(screen.getByRole("combobox", { name: "Area" })).toHaveValue("mobile");
      expect(versions()).toEqual(["Platform v5.2", "Platform v5.3"]);
    } finally {
      localStorage.removeItem(ROADMAP_AREA_KEY);
    }
  });

  it("should say what is missing when no epic is in the area and the category chosen", async () => {
    localStorage.removeItem(ROADMAP_AREA_KEY);
    try {
      const { user } = await open();
      await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "Core platform");
      await user.selectOptions(screen.getByRole("combobox", { name: "Area" }), "Mobile");
      await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("No epic of Core platform is in Mobile."));
      // The backend lists no category without an epic in the area: the one chosen can still be changed.
      expect(screen.getByRole("combobox", { name: "Category" })).toHaveValue("core-platform");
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

  it("should say in one line that it needs the team's service", async () => {
    await open({ mock: { state: "unreachable" } });
    expect(screen.getByRole("status")).toHaveTextContent(ROADMAP_NEEDS_SERVICE);
    expect(document.querySelector(".gl-version")).toBeNull();
  });

  it("should say so when the team's service is older than versions", async () => {
    const { api } = await open();
    cleanup();
    const read = api.roadmap.bind(api);
    // An older service ignores what it does not know and sends no versions.
    api.roadmap = async (query) => {
      const { releases: _releases, ...older } = await read(query);
      return older;
    };
    await open({ api });
    expect(screen.getByRole("status")).toHaveTextContent(VERSIONS_NOT_SENT);
    expect(document.querySelector(".gl-version")).toBeNull();
  });

  it("should show the same versions and tasks on a phone", async () => {
    const { user } = await open({ appInfo: PHONE });
    expect(versions()).toEqual(["Platform v5.1", "Platform v5.2", "Platform v5.3", "Platform v6.0", "Platform v5.0", "No version yet"]);
    expect(line("R-1")).toHaveTextContent("40% done · 3 left");
    const tasks = await tasksOf(user, "R-1");
    expect(refs(part(tasks, /^Left 3$/))).toHaveLength(3);
  });

  it("should read itself again when the roadmap changes", async () => {
    const { api, decisions } = await open();
    const before = decisions.getState().goals.view!;
    expect(line("R-7")).toHaveTextContent("No work listed yet");
    await api.joinEpic("R-7", { version: (await api.epic("R-7")).epic.version, item: { kind: "issue", repo: "dashpay/platform", number: 7199 }, move: false });
    await waitFor(() => expect(decisions.getState().goals.view).not.toBe(before));
    await waitFor(() => expect(line("R-7")).toHaveTextContent("0% done · 1 left"));
  });
});
