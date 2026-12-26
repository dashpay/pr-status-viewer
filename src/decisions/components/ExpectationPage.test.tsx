import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DecisionsError } from "../api";
import { dayText } from "../lib/expectationText";
import { createMockDecisionsApi } from "../mock/mockApi";
import { EXPECTATIONS } from "../nav";
import { EXPECTATION_CHANGED_NOTICE, EXPECTATIONS_NEED_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";
import { DecisionsDialogs } from "./DecisionsDialogs";

const DAY = 86_400_000;
const iso = (offset: number) => new Date(Date.now() + offset * DAY).toISOString().slice(0, 10);
const day = (offset: number) => dayText(iso(offset));

async function open(id: string, options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <DecisionsArea />
      <DecisionsDialogs />
    </>,
    { screen: { kind: "expectation", id, back: EXPECTATIONS }, ...options },
  );
  if (options.mock?.state !== "unreachable") await screen.findByRole("heading", { level: 2 });
  return { ...rendered, user: userEvent.setup() };
}

const fact = (name: string) => screen.getByText(name, { selector: "dt" }).nextElementSibling as HTMLElement;
/** The buttons of "Your move", in order. */
const moves = () => within(screen.getByRole("region", { name: "Your move" })).getAllByRole("button").map((b) => b.textContent);

describe("the expectation page", () => {
  it("should show what is expected, how it stands, the date and who expects it of whom", async () => {
    await open("E-1");
    expect(screen.getByRole("heading", { level: 2, name: "Post-quantum identity registration is complete on iOS." })).toBeInTheDocument();
    expect(screen.getByText("The 5.2 wallets cannot ship without it.")).toBeInTheDocument();
    const page = screen.getByRole("article", { name: "Expectation E-1" });
    expect(within(page).getAllByText("At risk").length).toBeGreaterThan(0);
    expect(fact("Expected by")).toHaveTextContent("You (QuantumExplorer)");
    expect(fact("Expected of")).toHaveTextContent("the mobile team (lklimek)");
    expect(fact("By")).toHaveTextContent(day(10));
    // The date moved once: the first one is kept and shown.
    expect(fact("First asked for")).toHaveTextContent(day(8));
    expect(fact("Project")).toHaveTextContent("dashpay/platform");
  });

  it("should say when an agent set it, in whose name and from where, and nothing of the kind on one a person set", async () => {
    await open("E-4");
    const page = screen.getByRole("article", { name: "Expectation E-4" });
    expect(within(page).getByText("Set by an agent")).toHaveAttribute("title", "An agent set this in lklimek's name. lklimek may not have seen it before it was sent.");
    // It is still lklimek's expectation of the viewer.
    expect(fact("Expected by")).toHaveTextContent("lklimek");
    expect(fact("Set by")).toHaveTextContent("An agent, on decide on lklimek's Mac, in thread thr_release-notes");
    expect(fact("Set by")).toHaveTextContent("Set by an agent for lklimek.");
    // The viewer answers it as any other.
    expect(moves()).toEqual(["Agree", "Offer another date", "Ask a follow-up", "Decline"]);
  });

  it("should not mark an expectation a person set", async () => {
    await open("E-1");
    expect(screen.queryByText("Set by an agent")).toBeNull();
    expect(screen.queryByText("Set by", { selector: "dt" })).toBeNull();
  });

  it("should say by how many days it is late, and name the expectation it serves as a link", async () => {
    const { user, app } = await open("E-3");
    expect(screen.getAllByText("Late").length).toBeGreaterThan(0);
    expect(fact("By")).toHaveTextContent(`${day(-2)}, 2 days late`);
    const serves = within(fact("Serves")).getByRole("button", { name: /^E-2/ });
    await user.click(serves);
    // It goes back to the list this page came from.
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-2", back: { kind: "expectations" } });
    expect(await screen.findByRole("heading", { level: 2, name: "The key signer supports the new key type." })).toBeInTheDocument();
  });

  it("should link what it is about: an epic on GitHub, a decision in the app", async () => {
    const { user, app } = await open("E-1");
    const about = screen.getByRole("region", { name: "What it is about" });
    expect(about).toHaveTextContent("Epic dashpay/platform#7005");
    expect(within(about).getByRole("link", { name: "dashpay/platform#7005" })).toHaveAttribute("href", "https://github.com/dashpay/platform/issues/7005");
    await user.click(within(about).getByRole("button", { name: "D-15" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-15", back: { kind: "expectations" } });
  });

  it("should name the agent in the exchange and give its source to screen readers", async () => {
    await open("E-5");
    const line = screen.getByText(/shumkov, through an agent, offered another date/);
    const title = "An agent made this move in shumkov's name, on decide on shumkov's Mac, in thread thr_rename.";
    expect(line).toHaveAttribute("title", title);
    expect(line.parentElement?.querySelector(".sr-only")).toHaveTextContent(title);
    expect(line).not.toHaveTextContent("thr_rename");
    expect(screen.queryByText("Set by an agent")).toBeNull();
  });

  it("should say when an agent gave the explanation in a trace", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const trace = await api.traceExpectation("E-1");
    trace.steps[2].explanations[0].setByAgent = { computer: "decide", thread: null };
    api.traceExpectation = async () => trace;
    await open("E-1", { api });
    expect(await screen.findByText("octo-dev, through an agent")).toBeInTheDocument();
  });

  it("should open a pull request it is about on GitHub", async () => {
    await open("E-5");
    const about = screen.getByRole("region", { name: "What it is about" });
    expect(within(about).getByRole("link", { name: "dashpay/platform#6101" })).toHaveAttribute("href", "https://github.com/dashpay/platform/pull/6101");
  });

  it("should offer exactly the viewer's moves, in the backend's order and with core's words", async () => {
    const first = await open("E-4");
    expect(first.decisions.getState().expectations["E-4"].moves).toEqual(["agree", "counter", "ask", "decline"]);
    expect(moves()).toEqual(["Agree", "Offer another date", "Ask a follow-up", "Decline"]);
  });

  it("should offer the other side's moves to the other side, and none to someone who takes no part", async () => {
    await open("E-5");
    // The viewer expects E-5, and the date was countered: accept it, keep theirs, ask again or withdraw.
    expect(moves()).toEqual(["Accept the date", "Keep the date", "Ask again", "Withdraw"]);
    expect(fact("Date offered")).toHaveTextContent(day(9));
    expect(fact("Answer")).toHaveTextContent("Waits on you");
  });

  it("should show no move panel on an expectation between other people", async () => {
    await open("E-2");
    expect(screen.queryByRole("region", { name: "Your move" })).toBeNull();
  });

  it("should send a move that carries nothing at once, with the version the page shows", async () => {
    const { user, api, decisions } = await open("E-4");
    const send = vi.spyOn(api, "moveExpectation");
    await user.click(screen.getByRole("button", { name: "Agree" }));
    await waitFor(() => expect(decisions.getState().expectations["E-4"].expectation.state).toEqual({ state: "agreed" }));
    expect(send).toHaveBeenCalledWith("E-4", { version: 1, move: "agree" });
    // The page now shows what the backend answered: agreed, and the moves that follow.
    await waitFor(() => expect(moves()).toEqual(["Offer another date", "Report as done", "Say why"]));
    expect(screen.getAllByText("On track").length).toBeGreaterThan(0);
    const exchange = within(screen.getByRole("region", { name: "The exchange" })).getAllByRole("listitem");
    expect(exchange[exchange.length - 1]).toHaveTextContent(`QuantumExplorer agreed to ${day(7)}.`);
  });

  it("should open a small form for a move that carries a date and text, and send just those fields", async () => {
    const { user, api, decisions } = await open("E-4");
    const send = vi.spyOn(api, "moveExpectation");
    await user.click(screen.getByRole("button", { name: "Offer another date" }));
    const form = screen.getByRole("dialog", { name: "Offer another date" });
    expect(within(form).getAllByRole("textbox")).toHaveLength(1);
    expect(within(form).getByLabelText("Date")).toHaveAccessibleDescription(`The date in force is ${day(7)}.`);
    await user.type(within(form).getByLabelText("Date"), iso(12));
    await user.type(within(form).getByRole("textbox", { name: /^Reason/ }), "Not before the freeze.");
    await user.click(within(form).getByRole("button", { name: "Offer another date" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send).toHaveBeenCalledWith("E-4", { version: 1, move: "counter", due: iso(12), reason: "Not before the freeze." });
    expect(decisions.getState().expectations["E-4"].expectation.state).toEqual({ state: "countered", due: iso(12), agreed: false });
    // It waits on the other side now. Offering yet another date is all that is left to the viewer.
    await waitFor(() => expect(moves()).toEqual(["Offer another date"]));
    expect(fact("Answer")).toHaveTextContent("Waits on lklimek");
    expect(fact("Date offered")).toHaveTextContent(day(12));
  });

  it("should show a problem the backend returns next to the field it names", async () => {
    const { user } = await open("E-4");
    await user.click(screen.getByRole("button", { name: "Decline" }));
    const form = screen.getByRole("dialog", { name: "Decline" });
    await user.click(within(form).getByRole("button", { name: "Decline" }));
    const reason = within(form).getByRole("textbox", { name: "Reason" });
    await waitFor(() => expect(reason).toHaveAttribute("aria-invalid", "true"));
    expect(reason).toHaveAccessibleDescription("The reason is empty.");

    await user.click(within(form).getByRole("button", { name: "Cancel" }));
    await user.click(screen.getByRole("button", { name: "Offer another date" }));
    const counter = screen.getByRole("dialog", { name: "Offer another date" });
    // The date already in force: the backend says so, beside the date.
    await user.type(within(counter).getByLabelText("Date"), iso(7));
    await user.click(within(counter).getByRole("button", { name: "Offer another date" }));
    await waitFor(() => expect(within(counter).getByLabelText("Date")).toHaveAttribute("aria-invalid", "true"));
    expect(within(counter).getByLabelText("Date")).toHaveAccessibleDescription(/That is the date already in force\./);
  });

  it("should let \"Say why\" name a sub-expectation or a decision as the cause", async () => {
    const { user, api } = await open("E-7");
    // Give it a sub-expectation to name.
    await act(async () => {
      await api.fileExpectation({
        key: "ui-key-sub-1",
        expectation: { what: "The cap is reviewed.", why: "", expectedOf: { kind: "person", login: "shumkov" }, due: iso(1), parent: "E-7", project: null, about: [] },
      });
    });
    await waitFor(() => expect(document.querySelector("[data-dl-row='E-9']")).not.toBeNull());
    const send = vi.spyOn(api, "moveExpectation");
    await user.click(screen.getByRole("button", { name: "Say why" }));
    const form = screen.getByRole("dialog", { name: "Say why" });
    const cause = within(form).getByRole("combobox", { name: /What it waited on/ });
    expect(within(cause).getAllByRole("option").map((o) => o.textContent)).toEqual(["Nothing in particular", "Sub-expectation E-9", "A decision"]);
    await user.type(within(form).getByRole("textbox", { name: "Note" }), "The review started late.");

    // A decision the register does not have: the backend says so, beside the field.
    await user.selectOptions(cause, "decision");
    await user.type(within(form).getByRole("textbox", { name: "Decision" }), "D-999");
    await user.click(within(form).getByRole("button", { name: "Say why" }));
    await waitFor(() => expect(within(form).getByRole("textbox", { name: "Decision" })).toHaveAccessibleDescription("There is no decision D-999."));

    await user.selectOptions(cause, "E-9");
    await user.click(within(form).getByRole("button", { name: "Say why" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send).toHaveBeenLastCalledWith("E-7", {
      version: 2,
      move: "explain",
      note: "The review started late.",
      because: { kind: "expectation", expectation: "E-9" },
    });
    const exchange = within(screen.getByRole("region", { name: "The exchange" })).getAllByRole("listitem");
    expect(exchange[exchange.length - 1]).toHaveTextContent("QuantumExplorer said why, naming sub-expectation E-9: “The review started late.”");
  });

  it("should read it again and say that it changed when someone else moved first", async () => {
    const { user, api, decisions } = await open("E-4");
    // The other side moves before this page hears of it.
    act(() => api.simulateExpectationMove("E-4", false));
    await user.click(screen.getByRole("button", { name: "Agree" }));
    expect(await screen.findByRole("status")).toHaveTextContent(EXPECTATION_CHANGED_NOTICE);
    expect(EXPECTATION_CHANGED_NOTICE).toBe("This expectation changed while you had it open, so it now shows the latest version.");
    expect(decisions.getState().expectations["E-4"].expectation.version).toBe(2);
    // The next move, against what is shown, goes through and clears the notice.
    await user.click(screen.getByRole("button", { name: "Agree" }));
    await waitFor(() => expect(decisions.getState().expectations["E-4"].expectation.state).toEqual({ state: "agreed" }));
    expect(screen.queryByText(EXPECTATION_CHANGED_NOTICE)).toBeNull();
  });

  it("should say the same in a move's form, and keep the form open", async () => {
    const { user, api } = await open("E-4");
    act(() => api.simulateExpectationMove("E-4", false));
    await user.click(screen.getByRole("button", { name: "Decline" }));
    const form = screen.getByRole("dialog", { name: "Decline" });
    await user.type(within(form).getByRole("textbox", { name: "Reason" }), "Not mine.");
    await user.click(within(form).getByRole("button", { name: "Decline" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent(EXPECTATION_CHANGED_NOTICE);
  });

  it("should tell the exchange oldest first, each step as one plain sentence", async () => {
    await open("E-1");
    const steps = within(screen.getByRole("region", { name: "The exchange" }))
      .getAllByRole("listitem")
      .map((li) => li.querySelector(".ex-exchange__text")?.textContent);
    expect(steps).toEqual([
      `QuantumExplorer expected this by ${day(8)}.`,
      "lklimek asked a follow-up: “Does that include the iPad layout?”",
      "QuantumExplorer replied: “No, phones only.”",
      `lklimek offered another date, ${day(10)}: “The signer lands two days later than that.”`,
      `QuantumExplorer accepted the date, ${day(10)}.`,
    ]);
    // Each says when.
    expect(within(screen.getByRole("region", { name: "The exchange" })).getAllByText(/ d ago$/).length).toBe(5);
  });

  it("should list the sub-expectations as rows, and open one", async () => {
    const { user, app } = await open("E-1");
    const subs = screen.getByRole("region", { name: "Sub-expectations" });
    await waitFor(() => expect(subs.querySelector("[data-dl-row='E-2']")).not.toBeNull());
    expect(subs.querySelector("[data-dl-row='E-2']")).toHaveTextContent("The key signer supports the new key type.");
    // The viewer expects E-1; adding a part of it is for whoever it is expected of.
    expect(within(subs).queryByRole("button", { name: "Add a sub-expectation" })).toBeNull();
    await user.click(subs.querySelector<HTMLElement>("[data-dl-row='E-2']")!);
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-2", back: { kind: "expectations" } });
  });

  it("should offer \"Add a sub-expectation\" only to whoever it is expected of, while it is open", async () => {
    const { user, decisions } = await open("E-7");
    const subs = screen.getByRole("region", { name: "Sub-expectations" });
    await user.click(within(subs).getByRole("button", { name: "Add a sub-expectation" }));
    expect(decisions.getState().dialog).toMatchObject({ kind: "newExpectation", parent: { expectation: { id: "E-7" } } });
    const form = await screen.findByRole("dialog", { name: "Add a sub-expectation" });
    expect(form).toHaveTextContent("E-7 The identity key cap change is ready to merge.");
  });

  it("should not offer it on one that is closed, even to whoever it was expected of", async () => {
    await open("E-6");
    expect(screen.getAllByText("Met").length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: "Add a sub-expectation" })).toBeNull();
    // Nothing is wrong with it: no trace.
    expect(screen.queryByRole("region", { name: "Why" })).toBeNull();
  });

  it("should show why it is at risk: the trace, each step one further in, ending where it slipped first", async () => {
    await open("E-1");
    const why = await screen.findByRole("region", { name: "Why" });
    await waitFor(() => expect(why.querySelectorAll("[data-ex-trace]")).toHaveLength(3));
    const steps = Array.from(why.querySelectorAll<HTMLElement>("[data-ex-trace]"));
    expect(steps.map((s) => [s.dataset.exTrace, s.dataset.exDepth])).toEqual([
      ["E-1", "0"],
      ["E-2", "1"],
      ["E-3", "2"],
    ]);
    // Indented by its depth.
    expect(steps.map((s) => s.style.marginLeft)).toEqual(["calc(0 * var(--ex-trace-step))", "calc(1 * var(--ex-trace-step))", "calc(2 * var(--ex-trace-step))"]);
    // The troubles, as sentences.
    expect(steps[0]).toHaveTextContent("Its date moved later than first asked.");
    expect(within(steps[2]).getByText("It is late.")).toBeInTheDocument();
    expect(within(steps[2]).getByText("Late")).toBeInTheDocument();
    expect(steps[2]).toHaveTextContent("2 days late");
    // Only the deepest late one is where it slipped first.
    expect(within(steps[2]).getByText("It slipped first here")).toBeInTheDocument();
    expect(within(steps[0]).queryByText("It slipped first here")).toBeNull();
    expect(within(steps[1]).queryByText("It slipped first here")).toBeNull();
    // What whoever it is expected of said, and what they named.
    expect(screen.queryByText(/through an agent/)).toBeNull();
    expect(steps[2]).toHaveTextContent("octo-dev");
    expect(steps[2]).toHaveTextContent("The review waits on the choice of key type. It waited on decision D-15.");
    expect(why).toHaveTextContent("A decision was named as a cause: D-15.");
  });

  it("should say why when the trace cannot be read, and still show the expectation", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    api.traceExpectation = async () => {
      throw new DecisionsError({ code: "rate_limited", message: "Too many calls. Try again in a moment." });
    };
    await open("E-1", { api });
    const why = await screen.findByRole("region", { name: "Why" });
    await waitFor(() => expect(why).toHaveTextContent("Too many calls. Try again in a moment."));
    expect(screen.getByRole("heading", { level: 2, name: "Post-quantum identity registration is complete on iOS." })).toBeInTheDocument();
  });

  it("should open a step of the trace", async () => {
    const { user, app } = await open("E-1");
    const why = await screen.findByRole("region", { name: "Why" });
    await user.click(await within(why).findByRole("button", { name: "E-3" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectation", id: "E-3", back: { kind: "expectations" } });
  });

  it("should not show a trace for one that is on track", async () => {
    await open("E-7");
    expect(screen.getAllByText("On track").length).toBeGreaterThan(0);
    expect(screen.queryByRole("region", { name: "Why" })).toBeNull();
  });

  it("should stand differently, and trace it, once a sub-expectation beneath it changes", async () => {
    const { api } = await open("E-7");
    expect(screen.queryByRole("region", { name: "Why" })).toBeNull();
    // The viewer needs a part of it from someone, due after E-7 itself: that puts E-7 at risk.
    await act(async () => {
      await api.fileExpectation({
        key: "ui-key-sub-2",
        expectation: { what: "The cap is reviewed.", why: "", expectedOf: { kind: "person", login: "shumkov" }, due: iso(5), parent: "E-7", project: null, about: [] },
      });
    });
    const why = await screen.findByRole("region", { name: "Why" });
    await waitFor(() => expect(why).toHaveTextContent("It is due after the expectation it serves."));
    expect(within(screen.getByRole("article")).getAllByText("At risk").length).toBeGreaterThan(0);
  });

  it("should go back to the list it came from", async () => {
    const { user, app } = await open("E-1");
    await user.click(screen.getByRole("button", { name: "Expectations" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectations" });
  });

  it("should say in one plain line that expectations need the team's service", async () => {
    await open("E-1", { mock: { state: "unreachable" } });
    expect(await screen.findByText(EXPECTATIONS_NEED_SERVICE)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("should read it once the app is signed in to the service again", async () => {
    const { decisions } = await renderDecisions(<DecisionsArea />, {
      screen: { kind: "expectation", id: "E-1", back: EXPECTATIONS },
      mock: { state: "signedOut" },
    });
    expect(await screen.findByText(EXPECTATIONS_NEED_SERVICE)).toBeInTheDocument();
    await act(async () => {
      await decisions.getState().signIn("dt_live_GOOD");
    });
    expect(await screen.findByRole("heading", { level: 2, name: "Post-quantum identity registration is complete on iOS." })).toBeInTheDocument();
    expect(screen.queryByText(EXPECTATIONS_NEED_SERVICE)).toBeNull();
  });

  it("should say so when there is no such expectation", async () => {
    await renderDecisions(<DecisionsArea />, { screen: { kind: "expectation", id: "E-99", back: EXPECTATIONS } });
    expect(await screen.findByText("There is no expectation E-99.")).toBeInTheDocument();
  });

  it("should be a full screen on a phone, with the moves and their forms", async () => {
    const { user, app, decisions } = await open("E-4", { appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    const page = screen.getByRole("dialog", { name: "E-4" });
    expect(within(page).getByRole("heading", { level: 2, name: "The 5.2 release notes are reviewed." })).toBeInTheDocument();
    expect(moves()).toEqual(["Agree", "Offer another date", "Ask a follow-up", "Decline"]);
    await user.click(within(page).getByRole("button", { name: "Ask a follow-up" }));
    const form = screen.getByRole("dialog", { name: "Ask a follow-up" });
    await user.type(within(form).getByRole("textbox", { name: "Follow-up" }), "Which sections?");
    await user.click(within(form).getByRole("button", { name: "Ask a follow-up" }));
    await waitFor(() => expect(decisions.getState().expectations["E-4"].expectation.state).toEqual({ state: "asked" }));
    await user.click(within(page).getByRole("button", { name: "Back" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "expectations" });
  });
});
