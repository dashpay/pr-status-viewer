import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockDecisionsApi } from "../mock/mockApi";
import { PHONE, renderDecisions } from "../testUtils";
import { TeamLog } from "./TeamLog";

const ids = () => Array.from(document.querySelectorAll<HTMLElement>(".dl-log [data-dl-row]")).map((b) => b.dataset.dlRow);
const rowOf = (id: string) => document.querySelector<HTMLElement>(`.dl-log [data-dl-row="${id}"]`)!.closest("li") as HTMLElement;

function day(daysAgo: number): string {
  const d = new Date(Date.now() - daysAgo * 86_400_000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

describe("the team log", () => {
  it("should list every answer, newest first, with what was chosen, why, who and when", async () => {
    await renderDecisions(<TeamLog />);
    await waitFor(() => expect(ids().length).toBeGreaterThan(0));
    expect(ids()).toEqual(["D-20", "D-21", "L-2", "D-10", "D-11", "D-9"]);
    const d10 = within(rowOf("D-10"));
    expect(d10.getByText(/Chose/)).toHaveTextContent('Chose option B, "Keep it behind a flag"');
    expect(d10.getByText("Two downstream tools still use it.")).toBeInTheDocument();
    expect(d10.getByText(/^lklimek ·/)).toHaveTextContent("lklimek · 3 d ago · dashpay/platform · rs-sdk");
  });

  it("should tag the viewer's own local decisions", async () => {
    await renderDecisions(<TeamLog />);
    await waitFor(() => expect(ids()).toContain("L-2"));
    expect(within(rowOf("L-2")).getByText("Only on this Mac")).toBeInTheDocument();
    expect(within(rowOf("D-10")).queryByText("Only on this Mac")).toBeNull();
  });

  it("should filter by person, sending the filter to the backend", async () => {
    const user = userEvent.setup();
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const events = vi.spyOn(api, "events");
    await renderDecisions(<TeamLog />, { api });
    await waitFor(() => expect(ids()).toHaveLength(6));
    await user.type(screen.getByRole("searchbox", { name: "Person" }), "lklimek");
    await waitFor(() => expect(ids()).toEqual(["D-10"]));
    expect(events).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "decided", person: "lklimek", cursor: null }));
  });

  it("should filter by project, area and text", async () => {
    const user = userEvent.setup();
    await renderDecisions(<TeamLog />);
    await waitFor(() => expect(ids()).toHaveLength(6));
    await user.type(screen.getByRole("searchbox", { name: "Area" }), "drive");
    await waitFor(() => expect(ids()).toEqual(["L-2", "D-11"]));
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    await waitFor(() => expect(ids()).toHaveLength(6));
    await user.type(screen.getByRole("searchbox", { name: "Project" }), "dashpay/pr-status-viewer");
    await waitFor(() => expect(ids()).toEqual(["D-20"]));
    await user.click(screen.getByRole("button", { name: "Clear filters" }));
    await user.type(screen.getByRole("searchbox", { name: "Search" }), "nonce");
    await waitFor(() => expect(ids()).toEqual(["D-21"]));
  });

  it("should filter by a date range", async () => {
    const user = userEvent.setup();
    await renderDecisions(<TeamLog />);
    await waitFor(() => expect(ids()).toHaveLength(6));
    const to = screen.getByLabelText("To");
    await user.type(to, day(4));
    await waitFor(() => expect(ids()).toEqual(["D-11", "D-9"]));
  });

  it("should keep all but the search behind More filters on a phone", async () => {
    const user = userEvent.setup();
    await renderDecisions(<TeamLog />, { appInfo: PHONE });
    await waitFor(() => expect(ids()).toHaveLength(6));
    expect(screen.getByRole("searchbox", { name: "Search" })).toBeInTheDocument();
    expect(screen.queryByRole("searchbox", { name: "Person" })).toBeNull();
    await user.click(await screen.findByRole("button", { name: "More filters" }));
    await user.type(screen.getByRole("searchbox", { name: "Person" }), "lklimek");
    await waitFor(() => expect(ids()).toEqual(["D-10"]));
    expect(screen.getByRole("button", { name: "Fewer filters" })).toHaveAttribute("aria-expanded", "true");
  });

  it("should say when nothing matches", async () => {
    const user = userEvent.setup();
    await renderDecisions(<TeamLog />);
    await waitFor(() => expect(ids()).toHaveLength(6));
    await user.type(screen.getByRole("searchbox", { name: "Person" }), "nobody");
    expect(await screen.findByText("No answers match these filters.")).toBeInTheDocument();
  });

  it("should page back with Show more", async () => {
    const user = userEvent.setup();
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const events = api.events.bind(api);
    api.events = (query) => events({ ...query, limit: 4 });
    await renderDecisions(<TeamLog />, { api });
    await waitFor(() => expect(ids()).toEqual(["D-20", "D-21", "L-2", "D-10"]));
    await user.click(screen.getByRole("button", { name: "Show more" }));
    await waitFor(() => expect(ids()).toEqual(["D-20", "D-21", "L-2", "D-10", "D-11", "D-9"]));
    expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
  });

  it("should open a decision and come back to the log", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<TeamLog />);
    await waitFor(() => expect(ids()).toContain("D-11"));
    await user.click(document.querySelector<HTMLElement>('.dl-log [data-dl-row="D-11"]')!);
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-11", back: { kind: "log" } });
  });
});
