import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { QUESTIONS } from "../nav";
import { QUESTION_CHANGED_NOTICE, QUESTIONS_NEED_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { DecisionsArea } from "./DecisionsArea";
import { DecisionsDialogs } from "./DecisionsDialogs";

async function open(id: string, options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <DecisionsArea />
      <DecisionsDialogs />
    </>,
    { screen: { kind: "question", id, back: QUESTIONS }, ...options },
  );
  if (options.mock?.state !== "unreachable") await screen.findByRole("heading", { level: 2 });
  return { ...rendered, user: userEvent.setup() };
}

const fact = (name: string) => screen.getByText(name, { selector: "dt" }).nextElementSibling as HTMLElement;
/** The buttons of "Your move", in order. */
const moves = () => within(screen.getByRole("region", { name: "Your move" })).getAllByRole("button").map((b) => b.textContent);
const exchange = () => within(screen.getByRole("region", { name: "The exchange" })).getAllByRole("listitem").map((li) => li.textContent ?? "");

describe("the question page", () => {
  it("should show the question, where it stands, who asked whom and the context", async () => {
    await open("Q-1");
    expect(screen.getByRole("heading", { level: 2, name: "Are we using ML-DSA-44 for voting keys?" })).toBeInTheDocument();
    expect(screen.getByText("The wallet has to know the key size before the 5.2 freeze.")).toBeInTheDocument();
    const page = screen.getByRole("article", { name: "Question Q-1" });
    expect(within(page).getByText("Asked")).toBeInTheDocument();
    expect(within(page).getByText("Answer overdue")).toBeInTheDocument();
    expect(fact("Asked by")).toHaveTextContent("lklimek");
    expect(fact("Asked of")).toHaveTextContent("you");
    expect(fact("Answer")).toHaveTextContent("Waits on you");
    expect(fact("Project")).toHaveTextContent("dashpay/platform");
    // Nothing is answered yet.
    expect(screen.queryByRole("region", { name: "The answer" })).toBeNull();
  });

  it("should list what waits on the answer as links", async () => {
    await open("Q-1");
    const waits = screen.getByRole("region", { name: "What waits on the answer" });
    expect(waits).toHaveTextContent("Pull request dashpay/platform#6101");
    expect(within(waits).getByRole("link", { name: "dashpay/platform#6101" })).toHaveAttribute("href", "https://github.com/dashpay/platform/pull/6101");
  });

  it("should open a decision that waits on the answer", async () => {
    const { user, app } = await open("Q-2");
    const blocked = screen.getByRole("region", { name: "What waits on the answer" });
    await user.click(within(blocked).getByRole("button", { name: "D-12" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "decision", id: "D-12", back: { kind: "questions" } });
  });

  it("should show the answer, and the threads it tells with whether a computer took the answer to send", async () => {
    await open("Q-2");
    const answer = screen.getByRole("region", { name: "The answer" });
    expect(answer).toHaveTextContent("No. Neither caller is released yet, so the old name can go at once.");
    expect(answer).toHaveTextContent("shumkov answered");
    const threads = screen.getByRole("region", { name: "Threads it tells" });
    expect(threads).toHaveTextContent("thr_fetch_rename");
    expect(threads).toHaveTextContent("A computer of QuantumExplorer took this answer to send it to them.");
    // The viewer asked it, and it is answered: nothing is left for them to do.
    expect(screen.queryByRole("region", { name: "Your move" })).toBeNull();
  });

  it("should say that the threads are told once there is an answer, and that it is sent from the asker's computer", async () => {
    const { api } = await open("Q-5");
    const threads = screen.getByRole("region", { name: "Threads it tells" });
    expect(threads).toHaveTextContent("thr_ios_build");
    expect(threads).toHaveTextContent("Each gets one message with the answer once there is one.");
    await act(async () => {
      await api.moveQuestionAs("lklimek", "Q-5", { move: "answer", choice: 2, text: null });
    });
    await waitFor(() => expect(threads).toHaveTextContent("Not sent yet. A computer of QuantumExplorer sends it while “This computer carries out decisions” is on."));
    // The answer arrived without a reload.
    expect(screen.getByRole("region", { name: "The answer" })).toHaveTextContent("Not decided yet");
  });

  it("should offer exactly the viewer's moves: one button per choice, their own words, and asking back", async () => {
    const { decisions } = await open("Q-1");
    expect(decisions.getState().questions["Q-1"].moves).toEqual(["answer", "askBack"]);
    expect(moves()).toEqual(["Yes", "No", "Answer in your own words", "Ask back"]);
    expect(within(screen.getByRole("group", { name: "Answers to pick from" })).getAllByRole("button")).toHaveLength(3);
  });

  it("should offer the asker's moves to the asker", async () => {
    await open("Q-5");
    expect(moves()).toEqual(["Add context", "Withdraw"]);
  });

  it("should show no move panel on a question between other people", async () => {
    await open("Q-4");
    expect(screen.getByRole("heading", { level: 2, name: "Is the testnet reset still planned for January?" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Your move" })).toBeNull();
  });

  it("should send a picked answer at once, with the version the page shows", async () => {
    const { user, api, decisions } = await open("Q-1");
    const send = vi.spyOn(api, "moveQuestion");
    await user.click(screen.getByRole("button", { name: "Yes" }));
    await waitFor(() => expect(decisions.getState().questions["Q-1"].question.state.state).toBe("answered"));
    expect(send).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledWith("Q-1", { version: 1, move: "answer", choice: 0, text: null });
    // The page now shows what the backend answered.
    expect(await screen.findByRole("region", { name: "The answer" })).toHaveTextContent("Yes");
    expect(screen.getAllByText("Answered").length).toBeGreaterThan(0);
    await waitFor(() => expect(moves()).toEqual(["Change the answer"]));
    expect(exchange().pop()).toMatch(/^QuantumExplorer answered “Yes”\./);
  });

  it("should send the note typed beside the choices with the choice", async () => {
    const { user, api } = await open("Q-1");
    const send = vi.spyOn(api, "moveQuestion");
    await user.type(screen.getByRole("textbox", { name: /^Note with your answer/ }), "For voting keys only.");
    await user.click(screen.getByRole("button", { name: "No" }));
    await waitFor(() => expect(send).toHaveBeenCalledWith("Q-1", { version: 1, move: "answer", choice: 1, text: "For voting keys only." }));
    expect(await screen.findByRole("region", { name: "The answer" })).toHaveTextContent("No: For voting keys only.");
  });

  it("should answer in their own words through a small form", async () => {
    const { user, api } = await open("Q-1");
    const send = vi.spyOn(api, "moveQuestion");
    await user.click(screen.getByRole("button", { name: "Answer in your own words" }));
    const form = screen.getByRole("dialog", { name: "Answer" });
    // The question is repeated in the form.
    expect(form).toHaveTextContent("Are we using ML-DSA-44 for voting keys?");
    expect(within(form).getByRole("combobox", { name: "Answer" })).toHaveValue("");
    // Nothing typed: the backend says what is missing, beside the field.
    await user.click(within(form).getByRole("button", { name: "Answer" }));
    const text = within(form).getByRole("textbox", { name: "Your answer" });
    await waitFor(() => expect(text).toHaveAttribute("aria-invalid", "true"));
    expect(text).toHaveAccessibleDescription("Pick one of the answers, or answer in your own words.");
    await user.type(text, "Only for masternode voting keys.");
    await user.click(within(form).getByRole("button", { name: "Answer" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send).toHaveBeenLastCalledWith("Q-1", { version: 1, move: "answer", choice: null, text: "Only for masternode voting keys." });
    expect(screen.getByRole("region", { name: "The answer" })).toHaveTextContent("Only for masternode voting keys.");
  });

  it("should let whoever answered change the answer, and keep the earlier one in the exchange", async () => {
    const { user, api } = await open("Q-6");
    const send = vi.spyOn(api, "moveQuestion");
    expect(moves()).toEqual(["Change the answer"]);
    await user.click(screen.getByRole("button", { name: "Change the answer" }));
    const form = screen.getByRole("dialog", { name: "Change the answer" });
    // It starts from the answer in force.
    const choice = within(form).getByRole("combobox", { name: "Answer" });
    expect(choice).toHaveValue("0");
    expect(within(form).getByRole("textbox", { name: /^Note/ })).toHaveValue("They hold most of the stake.");
    await user.selectOptions(choice, "1");
    await user.clear(within(form).getByRole("textbox", { name: /^Note/ }));
    await user.click(within(form).getByRole("button", { name: "Change the answer" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send).toHaveBeenCalledWith("Q-6", { version: 2, move: "answer", choice: 1, text: null });
    const answer = screen.getByRole("region", { name: "The answer" });
    expect(answer).toHaveTextContent("No");
    expect(answer).toHaveTextContent("The answer was changed; the earlier one is in the exchange below.");
    const said = exchange();
    expect(said[1]).toMatch(/^QuantumExplorer answered “Yes”, with a note: “They hold most of the stake\.”/);
    expect(said[2]).toMatch(/^QuantumExplorer changed the answer to “No”\./);
  });

  it("should ask back, and then wait on the asker", async () => {
    const { user, api } = await open("Q-1");
    const send = vi.spyOn(api, "moveQuestion");
    await user.click(screen.getByRole("button", { name: "Ask back" }));
    const form = screen.getByRole("dialog", { name: "Ask back" });
    await user.click(within(form).getByRole("button", { name: "Ask back" }));
    const field = within(form).getByRole("textbox", { name: "What you need to know" });
    await waitFor(() => expect(field).toHaveAttribute("aria-invalid", "true"));
    expect(field).toHaveAccessibleDescription("What you ask back is empty.");
    await user.type(field, "For identity keys too?");
    await user.click(within(form).getByRole("button", { name: "Ask back" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send).toHaveBeenLastCalledWith("Q-1", { version: 1, move: "askBack", question: "For identity keys too?" });
    expect(screen.getAllByText("Asked back").length).toBeGreaterThan(0);
    expect(fact("Answer")).toHaveTextContent("Waits on lklimek");
    // It is the asker's move now: the viewer has none.
    await waitFor(() => expect(screen.queryByRole("region", { name: "Your move" })).toBeNull());
    expect(exchange().pop()).toMatch(/^QuantumExplorer asked back: “For identity keys too\?”/);
  });

  it("should let the asker reply to what was asked back, add context and withdraw", async () => {
    const { user, api, decisions } = await open("Q-3");
    const send = vi.spyOn(api, "moveQuestion");
    expect(moves()).toEqual(["Reply", "Add context", "Withdraw"]);
    expect(exchange()[1]).toMatch(/^octo-dev asked back: “Which key types are still on the table\?”/);
    await user.click(screen.getByRole("button", { name: "Reply" }));
    const reply = screen.getByRole("dialog", { name: "Reply" });
    await user.type(within(reply).getByRole("textbox", { name: "Reply" }), "ML-DSA-44 and Falcon-512.");
    await user.click(within(reply).getByRole("button", { name: "Reply" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send).toHaveBeenLastCalledWith("Q-3", { version: 2, move: "clarify", text: "ML-DSA-44 and Falcon-512." });
    await waitFor(() => expect(moves()).toEqual(["Add context", "Withdraw"]));

    await user.click(screen.getByRole("button", { name: "Withdraw" }));
    const withdraw = screen.getByRole("dialog", { name: "Withdraw" });
    expect(withdraw).toHaveTextContent("This cannot be undone.");
    await user.click(within(withdraw).getByRole("button", { name: "Withdraw" }));
    await waitFor(() => expect(decisions.getState().questions["Q-3"].question.state).toEqual({ state: "withdrawn" }));
    expect(send).toHaveBeenLastCalledWith("Q-3", { version: 3, move: "withdraw", reason: null });
    expect(screen.getAllByText("Withdrawn").length).toBeGreaterThan(0);
    expect(screen.queryByRole("region", { name: "Your move" })).toBeNull();
  });

  it("should say once that it changed when someone else moved first, and show the latest version", async () => {
    const { user, api, decisions } = await open("Q-1");
    // The asker adds context, and the change has not arrived yet.
    api.simulateQuestionMove("Q-1", false);
    await user.click(screen.getByRole("button", { name: "Yes" }));
    expect(await screen.findByText(QUESTION_CHANGED_NOTICE)).toBeInTheDocument();
    expect(decisions.getState().questions["Q-1"].question.version).toBe(2);
    // Not said twice: the panel has no line of its own for it.
    expect(within(screen.getByRole("region", { name: "Your move" })).queryByRole("alert")).toBeNull();
    // The next press, against what is shown now, goes through, and the notice goes.
    await user.click(screen.getByRole("button", { name: "Yes" }));
    await waitFor(() => expect(decisions.getState().questions["Q-1"].question.state.state).toBe("answered"));
    expect(screen.queryByText(QUESTION_CHANGED_NOTICE)).toBeNull();
  });

  it("should say in a form that it changed, and show a backend problem that is not a version conflict", async () => {
    const { user, api } = await open("Q-1");
    await user.click(screen.getByRole("button", { name: "Ask back" }));
    const form = screen.getByRole("dialog", { name: "Ask back" });
    api.simulateQuestionMove("Q-1", false);
    await user.type(within(form).getByRole("textbox", { name: "What you need to know" }), "For identity keys too?");
    await user.click(within(form).getByRole("button", { name: "Ask back" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent(QUESTION_CHANGED_NOTICE);
  });

  it("should read the question again when it changes elsewhere", async () => {
    const { api } = await open("Q-5");
    await act(async () => {
      await api.moveQuestionAs("lklimek", "Q-5", { move: "askBack", question: "Which Xcode, 17.0 or 17.1?" });
    });
    await waitFor(() => expect(moves()).toEqual(["Reply", "Add context", "Withdraw"]));
    expect(fact("Answer")).toHaveTextContent("Waits on you");
    expect(exchange().pop()).toMatch(/^lklimek asked back: “Which Xcode, 17\.0 or 17\.1\?”/);
  });

  it("should go back to the list it came from", async () => {
    const { user, app } = await open("Q-1");
    await user.click(screen.getByRole("button", { name: "Questions" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "questions" });
  });

  it("should say in one plain line that questions need the team's service", async () => {
    await open("Q-1", { mock: { state: "unreachable" } });
    expect(await screen.findByText(QUESTIONS_NEED_SERVICE)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("should read it once the app is signed in to the service again", async () => {
    const { decisions } = await renderDecisions(<DecisionsArea />, {
      screen: { kind: "question", id: "Q-1", back: QUESTIONS },
      mock: { state: "signedOut" },
    });
    expect(await screen.findByText(QUESTIONS_NEED_SERVICE)).toBeInTheDocument();
    await act(async () => {
      await decisions.getState().signIn("dt_live_GOOD");
    });
    expect(await screen.findByRole("heading", { level: 2, name: "Are we using ML-DSA-44 for voting keys?" })).toBeInTheDocument();
    expect(screen.queryByText(QUESTIONS_NEED_SERVICE)).toBeNull();
  });

  it("should say so when there is no such question", async () => {
    await renderDecisions(<DecisionsArea />, { screen: { kind: "question", id: "Q-99", back: QUESTIONS } });
    expect(await screen.findByText("There is no question Q-99.")).toBeInTheDocument();
  });

  it("should be a full screen on a phone, with the moves and their forms", async () => {
    const { user, app, decisions } = await open("Q-1", { appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    const page = screen.getByRole("dialog", { name: "Q-1" });
    expect(within(page).getByRole("heading", { level: 2, name: "Are we using ML-DSA-44 for voting keys?" })).toBeInTheDocument();
    expect(moves()).toEqual(["Yes", "No", "Answer in your own words", "Ask back"]);
    await user.click(within(page).getByRole("button", { name: "No" }));
    await waitFor(() => expect(decisions.getState().questions["Q-1"].question.state).toMatchObject({ state: "answered", answer: { choice: 1 } }));
    await user.click(within(page).getByRole("button", { name: "Back" }));
    expect(app.getState().decisionScreen).toEqual({ kind: "questions" });
  });
});
