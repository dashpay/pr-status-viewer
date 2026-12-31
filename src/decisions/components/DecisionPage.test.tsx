import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createMockDecisionsApi, MOCK_QUEUED_REASON } from "../mock/mockApi";
import { NEEDS_ME } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";

const open = (id: string, options: Parameters<typeof renderDecisions>[1] = {}) =>
  renderDecisions(<DecisionsArea />, { screen: { kind: "decision", id, back: NEEDS_ME }, ...options });

const option = (title: string) => screen.getByRole("article", { name: title });

describe("the decision page", () => {
  it("should show the question, why it matters, and where it stands in words", async () => {
    await open("D-12");
    expect(screen.getByRole("heading", { level: 2, name: "Should the SDK's fetch call be renamed before 5.2?" })).toBeInTheDocument();
    expect(screen.getByText(/Two pull requests build on the name/)).toBeInTheDocument();
    expect(screen.getByText("Needs you")).toBeInTheDocument();
    expect(screen.getByText("High")).toBeInTheDocument();
    expect(screen.getByText("You (QuantumExplorer)")).toBeInTheDocument();
    expect(screen.getByText("1 pull request, 1 thread, 1 new thread, 1 epic")).toBeInTheDocument();
  });

  it("should say in words how much thought grading needs when it is not the usual", async () => {
    // Filed as simple to grade: said beside the marks, and the grading names the model that ran.
    await open("D-23");
    expect(screen.getByText("Grading: simple").closest(".dl-head__marks")).not.toBeNull();
    expect(screen.getByText(/Graded by claude-opus-5-6 at high effort on Sam's Mac Studio \(QuantumExplorer\)/, { selector: ".dl-grading__by" })).toBeInTheDocument();
  });

  it("should say nothing about the grading's depth when nothing was said", async () => {
    await open("D-12");
    expect(screen.queryByText(/^Grading: /)).toBeNull();
  });

  it("should say plainly when the author and the grader disagree", async () => {
    await open("D-12");
    const picks = screen.getByRole("region", { name: "Picks" });
    expect(within(picks).getByText("B, “Rename it now”")).toBeInTheDocument();
    expect(within(picks).getByText("A, “Keep the old name”")).toBeInTheDocument();
    expect(within(picks).getByRole("note")).toHaveTextContent("They disagree: the grader picks B, the author picks A.");
  });

  it("should not say they disagree when they agree", async () => {
    await open("D-14");
    expect(screen.queryByText(/They disagree/)).toBeNull();
    expect(screen.getByText("They agree.")).toBeInTheDocument();
  });

  it("should draw each option with its letter, marks and seven labelled scores", async () => {
    await open("D-12");
    const b = within(option("Rename it now"));
    expect(b.getByText("Grader's pick")).toBeInTheDocument();
    expect(b.getByText("The grader gives it B")).toBeInTheDocument();
    expect(b.getByText("Small: hours")).toBeInTheDocument();
    const fit = b.getByRole("meter", { name: "Fit to the goal" });
    expect(fit).toHaveAttribute("aria-valuenow", "9");
    expect(fit).toHaveAttribute("aria-valuetext", "9 out of 10");
    expect(b.getByRole("meter", { name: "Long term value" })).toHaveAttribute("aria-valuenow", "8");
    expect(b.getAllByRole("meter")).toHaveLength(7);
    expect(b.getAllByText("9/10").length).toBeGreaterThan(0);
    expect(within(option("Keep the old name")).getByText("Author's pick")).toBeInTheDocument();
    expect(within(option("Decide after the release is cut")).getByText("Added by the grader")).toBeInTheDocument();
  });

  it("should say in words how much each score counts, and still show the ones that count least", async () => {
    await open("D-12");
    const b = within(option("Rename it now"));
    const names = (heading: string) =>
      within(b.getByRole("list", { name: heading }))
        .getAllByRole("meter")
        .map((meter) => meter.getAttribute("aria-label"));
    expect(names("Counts most")).toEqual(["Fit to the goal", "Long term value"]);
    expect(names("Counts a little less")).toEqual(["Consensus and security", "Agrees with the rules"]);
    expect(names("Counts least")).toEqual(["Easy to undo", "Little work", "Frees the work fast"]);
    expect(b.queryByText(/Graded before long term value/)).toBeNull();
    // Quick, free and easy to undo, but worth little later: it no longer makes a B.
    const a = within(option("Keep the old name"));
    expect(a.getByRole("meter", { name: "Little work" })).toHaveAttribute("aria-valuenow", "10");
    expect(a.getByText("The grader gives it C")).toBeInTheDocument();
  });

  it("should show a grading from before long term value with its six scores, and say they count the same", async () => {
    await open("D-19");
    const a = within(option("Make them the default"));
    expect(a.getAllByRole("meter")).toHaveLength(6);
    expect(a.queryByRole("meter", { name: "Long term value" })).toBeNull();
    expect(a.queryByText("Counts most")).toBeNull();
    expect(a.getByText("Graded before long term value was scored. These six count the same.")).toBeInTheDocument();
    expect(a.getByText("The grader gives it B")).toBeInTheDocument();
  });

  it("should offer the decider the choices, and nobody else", async () => {
    await open("D-12");
    expect(screen.getByRole("button", { name: "Choose B" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Give another answer" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Defer…" })).toBeInTheDocument();
  });

  it("should not let someone who is not the decider answer", async () => {
    await open("D-22");
    expect(screen.getByText("Decider").nextElementSibling).toHaveTextContent("lklimek");
    expect(screen.queryByRole("button", { name: /^Choose / })).toBeNull();
    expect(screen.queryByRole("button", { name: "Give another answer" })).toBeNull();
  });

  it("should say a grading may be out of date, why, and grade it again", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-16");
    const stale = screen.getByRole("region", { name: /May be out of date/ });
    expect(stale).toHaveTextContent("Pull request dashpay/platform#6002 has new commits since the grading.");
    await user.click(within(stale).getByRole("button", { name: "Grade again" }));
    // Asked for, the grading runs while the decision stays with its decider.
    expect(await screen.findByText(/^Grading asked for\./)).toBeInTheDocument();
    expect(decisions.getState().views["D-16"].decision.status.state).toBe("needsYou");
    expect(screen.queryByRole("button", { name: "Grade again" })).toBeNull();
    expect(screen.getByRole("button", { name: "Give another answer" })).toBeInTheDocument();
  });

  it("should offer to grade a decision filed without a grading, and keep it answerable", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-18");
    expect(screen.getByRole("region", { name: "Picks" })).toHaveTextContent("Not graded yet");
    expect(screen.queryByText(/^Grading asked for\./)).toBeNull();
    await user.click(screen.getByRole("button", { name: "Grade" }));
    // The job is for the computers of whoever asked: the viewer's own.
    expect(await screen.findByText(/^Grading asked for\./)).toHaveTextContent("It runs on a computer of yours that carries out decisions");
    expect(screen.queryByRole("button", { name: "Grade" })).toBeNull();
    expect(decisions.getState().views["D-18"].decision.status.state).toBe("needsYou");
  });

  it("should say whose computer a grading waits for, and offer to grade on the viewer's own", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-18");
    // Someone else asked: the job waits for their computer.
    const asked = { ...decisions.getState().history["D-18"]![0] };
    asked.event = { ...asked.event, id: "e_asked", kind: "gradingRequested", who: { login: "shumkov", thread: null }, summary: "Asked for a grading." };
    act(() => decisions.setState((s) => ({ history: { ...s.history, "D-18": [...(s.history["D-18"] ?? []), asked] } })));
    const line = await screen.findByText(/^Grading asked for\./);
    expect(line).toHaveTextContent("It runs on a computer of shumkov that carries out decisions");
    expect(line).toHaveTextContent("you can have yours grade it instead");
    expect(screen.queryByRole("button", { name: "Ask again" })).toBeNull();
    // Asking moves the job to the viewer's computers, and the page says so.
    await user.click(screen.getByRole("button", { name: "Grade on my computer" }));
    expect(await screen.findByText(/It runs on a computer of yours/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Ask again" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Grade on my computer" })).toBeNull();
  });

  it("should say a grading was asked for, and offer only to ask again meanwhile", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-17");
    expect(await screen.findByText(/^Grading asked for\./)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Grade/ })).toBeNull();
    // Asking again is safe: a waiting job is the answer, a failed one starts over.
    await user.click(screen.getByRole("button", { name: "Ask again" }));
    expect(decisions.getState().views["D-17"].decision.status.state).toBe("needsYou");
    expect(screen.getByText(/^Grading asked for\./)).toBeInTheDocument();
  });

  it("should let whoever asked cancel a grading that waits, and offer to grade again after", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-18");
    await user.click(screen.getByRole("button", { name: "Grade" }));
    expect(await screen.findByText(/^Grading asked for\./)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel the grading" }));
    // Nothing waits any more: the page offers a grading again, and the
    // history says it was cancelled.
    expect(await screen.findByRole("button", { name: "Grade" })).toBeInTheDocument();
    expect(screen.queryByText(/^Grading asked for\./)).toBeNull();
    expect(decisions.getState().views["D-18"].decision.status.state).toBe("needsYou");
    const history = decisions.getState().history["D-18"] ?? [];
    expect(history[history.length - 1].event.summary).toBe("Cancelled the grading that was asked for.");
  });

  it("should offer to cancel someone else's waiting grading only to the decider", async () => {
    const { decisions } = await open("D-18");
    const view = decisions.getState().views["D-18"];
    const asked = { ...decisions.getState().history["D-18"]![0] };
    asked.event = { ...asked.event, id: "e_asked", kind: "gradingRequested", who: { login: "shumkov", thread: null }, summary: "Asked for a grading." };
    act(() => decisions.setState((s) => ({ history: { ...s.history, "D-18": [...(s.history["D-18"] ?? []), asked] } })));
    expect(await screen.findByText(/^Grading asked for\./)).toBeInTheDocument();
    const me = decisions.getState().me?.login;
    const viewerDecides = view.decision.decider === me;
    expect(screen.queryByRole("button", { name: "Cancel the grading" }) !== null).toBe(viewerDecides);
    // With the decision handed to someone else, the viewer is neither.
    act(() =>
      decisions.setState((s) => ({
        views: { ...s.views, "D-18": { ...view, decision: { ...view.decision, decider: viewerDecides ? "someone-else" : (me ?? "sam") } } },
      })),
    );
    expect(screen.queryByRole("button", { name: "Cancel the grading" }) !== null).toBe(!viewerDecides);
    expect(screen.getByRole("button", { name: "Grade on my computer" })).toBeInTheDocument();
  });

  it("should mark a local decision, and move it to its readers or the whole team on a desktop", async () => {
    const user = userEvent.setup();
    const { app, api } = await open("L-3");
    expect(screen.getAllByText("Only on this Mac").length).toBeGreaterThan(0);
    expect(screen.getByText(/never sent to the team's service/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Change who can read it…" }));
    const dialog = screen.getByRole("dialog", { name: "Who can read L-3?" });
    const send = within(dialog).getByRole("button", { name: "Change who can read it" });
    expect(within(dialog).getByRole("radio", { name: "Only on this Mac (now)" })).toBeChecked();
    expect(send).toBeDisabled();
    await user.click(within(dialog).getByRole("radio", { name: "The whole team" }));
    expect(dialog).toHaveTextContent("Everyone on the team can read it from now on, and that cannot be taken back.");
    await user.click(within(dialog).getByRole("radio", { name: "Restricted" }));
    expect(dialog).toHaveTextContent("DCG team members can read it from now on");
    await user.click(send);
    await waitFor(() => expect(app.getState().decisionScreen).toMatchObject({ kind: "decision", id: expect.stringMatching(/^S-/) }));
    // The one it was says where it went.
    const { id } = app.getState().decisionScreen as { id: string };
    expect((await api.read("L-3")).decision.status).toEqual({ state: "replaced", by: id });
    // Opened by its old number, it leads on to the new one.
    act(() => app.getState().setDecisionScreen({ kind: "decision", id: "L-3", back: { kind: "needsMe" } }));
    await user.click(await screen.findByRole("button", { name: `Open ${id}` }));
    expect(app.getState().decisionScreen).toMatchObject({ kind: "decision", id });
  });

  it("should take a team decision off the server on a desktop, and say what stays there", async () => {
    const user = userEvent.setup();
    const { app, api } = await open("D-12");
    await user.click(screen.getByRole("button", { name: "More…" }));
    await user.click(screen.getByRole("menuitem", { name: "Change who can read it…" }));
    const dialog = screen.getByRole("dialog", { name: "Who can read D-12?" });
    await user.click(within(dialog).getByRole("radio", { name: "Only on this Mac" }));
    expect(dialog).toHaveTextContent("whoever can read it now still can");
    await user.click(within(dialog).getByRole("button", { name: "Change who can read it" }));
    await waitFor(() => expect(app.getState().decisionScreen).toMatchObject({ kind: "decision", id: expect.stringMatching(/^L-/) }));
    expect((await api.read("D-12")).decision.status).toEqual({ state: "withdrawn" });
  });

  it("should not offer this Mac on a phone", async () => {
    const user = userEvent.setup();
    await open("D-12", { appInfo: PHONE });
    await user.click(screen.getByRole("button", { name: "More…" }));
    await user.click(screen.getByRole("menuitem", { name: "Change who can read it…" }));
    const dialog = screen.getByRole("dialog", { name: "Who can read D-12?" });
    expect(within(dialog).getAllByRole("radio")).toHaveLength(2);
    expect(within(dialog).queryByRole("radio", { name: /Only on this Mac/ })).toBeNull();
  });

  it("should say who can read a restricted decision", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const { decision: held } = await api.read("D-12");
    const filed = await api.file({
      key: "restricted-1",
      thread: null,
      filing: { ...held, links: [], linkedDecisions: [], visibility: "restricted" },
    });
    const id = filed.decision.decision.id;
    expect(id).toMatch(/^S-/);
    await open(id, { api });
    expect(screen.getAllByText("Restricted").length).toBeGreaterThan(0);
    expect(screen.getByText(/only DCG team members, its decider, whoever filed it and any colleague involved can read it/)).toBeInTheDocument();
    expect(screen.queryByText("Only on this Mac")).toBeNull();
  });

  it("should let the decider make a team decision restricted and show it to the team again, under the same number", async () => {
    const user = userEvent.setup();
    const { app } = await open("D-12");
    const choose = async (from: string, to: string) => {
      await user.click(screen.getByRole("button", { name: "More…" }));
      await user.click(screen.getByRole("menuitem", { name: "Change who can read it…" }));
      const dialog = screen.getByRole("dialog", { name: `Who can read ${from}?` });
      await user.click(within(dialog).getByRole("radio", { name: to }));
      return dialog;
    };
    const send = (dialog: HTMLElement) => user.click(within(dialog).getByRole("button", { name: "Change who can read it" }));
    const dialog = await choose("D-12", "Restricted");
    expect(dialog).toHaveTextContent("For everyone else it is gone");
    expect(dialog).toHaveTextContent("What they read before, and what is already on GitHub or in a backup, stays.");
    await send(dialog);
    await waitFor(() => expect(app.getState().decisionScreen).toMatchObject({ kind: "decision", id: "S-12" }));
    expect((await screen.findAllByText("Restricted")).length).toBeGreaterThan(0);

    const back = await choose("S-12", "The whole team");
    expect(back).toHaveTextContent("Its history until now stays with those who can read it today.");
    await send(back);
    await waitFor(() => expect(app.getState().decisionScreen).toMatchObject({ kind: "decision", id: "D-12" }));
  });

  it("should offer nobody but the decider to change who can read it", async () => {
    const user = userEvent.setup();
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const page = await api.list({ limit: 200 });
    const other = page.items.find((v) => v.decision.decider !== "QuantumExplorer" && v.decision.id.startsWith("D-"));
    await open(other!.decision.id, { api });
    const more = screen.queryByRole("button", { name: "More…" });
    if (more) await user.click(more);
    expect(screen.queryByRole("menuitem", { name: "Change who can read it…" })).toBeNull();
  });

  it("should never offer to move a team decision, nor anything of the desktop on a phone", async () => {
    const user = userEvent.setup();
    await open("L-3", { appInfo: PHONE });
    await user.click(screen.getByRole("button", { name: "More…" }));
    const items = screen.getAllByRole("menuitem").map((i) => i.textContent);
    expect(items).not.toContain("Change who can read it…");
    expect(screen.queryByRole("button", { name: "Change who can read it…" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Your question for the grader" })).toBeNull();
  });

  it("should draw a blocked pull request the app knows as the list's row, and other links as words", async () => {
    await open("D-16");
    const blocks = screen.getByRole("region", { name: "What it blocks" });
    expect(within(blocks).getByText((_, el) => el?.getAttribute("data-pr-row") === "dashpay/platform#6002")).toBeInTheDocument();
    expect(within(blocks).getByRole("link", { name: "dashpay/platform#5529" })).toHaveAttribute("href", "https://github.com/dashpay/platform/issues/5529");
  });

  it("should show where each action of an answer stands, and retry a failed one", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-21");
    const panel = screen.getByRole("region", { name: "What the answer runs" });
    expect(panel).toHaveTextContent("Running on Sam's Mac Studio");
    expect(panel).toHaveTextContent(`Waiting for a free pull request slot: ${MOCK_QUEUED_REASON}`);
    expect(panel).toHaveTextContent("Done: started thread thr_nonce_fix");
    expect(panel).toHaveTextContent("Failed: GitHub answered 502 Bad Gateway.");
    await user.click(within(panel).getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(decisions.getState().actions["D-21"].find((a) => a.action.id === "a_6")?.action.state.state).toBe("planned"));
    expect(panel).not.toHaveTextContent("Failed:");
  });

  it("should offer to run actions an answer left waiting", async () => {
    const user = userEvent.setup();
    const { decisions } = await open("D-20");
    const panel = screen.getByRole("region", { name: "What the answer runs" });
    expect(within(panel).getByRole("status")).toHaveTextContent("2 actions wait for you to confirm. Nothing runs until you do.");
    await user.click(within(panel).getByRole("button", { name: "Run the planned actions" }));
    await waitFor(() => expect(decisions.getState().actions["D-20"].every((a) => a.action.state.state === "planned")).toBe(true));
    expect(within(panel).queryByRole("button", { name: "Run the planned actions" })).toBeNull();
    expect(panel).toHaveTextContent("Waiting for a computer");
  });

  it("should keep a history, newest last, and add a comment to it", async () => {
    const user = userEvent.setup();
    await open("D-12");
    const history = screen.getByRole("region", { name: "History" });
    const items = within(history).getAllByRole("listitem");
    expect(items[0]).toHaveTextContent("Filed the decision");
    expect(within(history).getByText("The rename also touches the JS SDK's wrapper, one line there too.")).toBeInTheDocument();
    await user.type(within(history).getByRole("textbox", { name: "Comment" }), "Fine by me.");
    await user.click(within(history).getByRole("button", { name: "Comment" }));
    await waitFor(() => {
      const items = within(history).getAllByRole("listitem");
      expect(items[items.length - 1]).toHaveTextContent("Fine by me.");
    });
    expect(within(history).getByRole("textbox", { name: "Comment" })).toHaveValue("");
  });

  it("should say once, plainly, that the decision changed under an edit, and show the new version", async () => {
    const user = userEvent.setup();
    const { api, decisions } = await open("D-12");
    // Someone else edits it before this page hears of it.
    const before = decisions.getState().views["D-12"].decision.version;
    act(() => api.simulateEdit("D-12", false));
    await user.click(screen.getByRole("button", { name: "Defer…" }));
    const dialog = screen.getByRole("dialog", { name: "Defer" });
    await user.click(within(dialog).getByRole("button", { name: "Defer" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("This decision changed while you had it open, so it now shows the latest version.");
    await waitFor(() => expect(decisions.getState().views["D-12"].decision.version).toBe(before + 1));
    expect(screen.getAllByText("This decision changed while you had it open, so it now shows the latest version.").length).toBeGreaterThan(0);
  });

  it("should say that an agent closed it, for whom, from where and why", async () => {
    const user = userEvent.setup();
    await open("D-7");
    expect(screen.getByText("Closed by an agent").closest(".dl-head__marks")).not.toBeNull();
    const why = screen.getByRole("region", { name: "Why it was closed" });
    expect(within(why).getByText("The name is the agent's own call. Nothing waits on it.")).toBeInTheDocument();
    expect(why).toHaveTextContent("Closed by an agent for you on decide on Sam's Mac, in thread thr_cleanup");
    // Its history says the same, with the thread beside the person.
    const line = await screen.findByText(/^Marked as not a decision, through an agent on decide on Sam's Mac\. The name is/);
    expect(line.closest("li")).toHaveTextContent("QuantumExplorer through thread thr_cleanup");
    // Closed is final: nothing is offered.
    // Closed is final. Who can read it is still its decider's to change.
    await user.click(screen.getByRole("button", { name: "More…" }));
    expect(screen.getAllByRole("menuitem").map((i) => i.textContent)).toEqual(["Change who can read it…"]);
  });

  it("should not say so of one a person closed", async () => {
    await open("D-8");
    expect(screen.getByText("Withdrawn")).toBeInTheDocument();
    expect(screen.queryByText(/by an agent/)).toBeNull();
    expect(screen.queryByRole("region", { name: "Why it was closed" })).toBeNull();
  });

  it("should say that an agent moved it here, for whom, from where and which one it was", async () => {
    await open("D-23");
    const fact = screen.getByText("Moved", { selector: "dt" }).closest("div");
    expect(fact).toHaveTextContent("Moved here by an agent for you on decide on Sam's Mac, in thread thr_share. It was L-1");
    expect(await screen.findByText("Moved the decision here from L-1, through an agent on decide on Sam's Mac, for QuantumExplorer to answer.")).toBeInTheDocument();
  });

  it("should not say so of one that was filed for the team", async () => {
    await open("D-12");
    expect(screen.queryByText("Moved", { selector: "dt" })).toBeNull();
    expect(screen.queryByText(/Moved here by an agent/)).toBeNull();
  });

  it("should go back to the list it came from", async () => {
    const user = userEvent.setup();
    const { app } = await renderDecisions(<DecisionsArea />, { screen: { kind: "decision", id: "D-12", back: { kind: "log" } } });
    await user.click(screen.getByRole("button", { name: "Team log" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "log" });
  });
});
