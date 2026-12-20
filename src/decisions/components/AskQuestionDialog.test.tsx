import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DecisionsError } from "../api";
import { createMockDecisionsApi } from "../mock/mockApi";
import { QUESTIONS_NEED_SERVICE } from "../state/store";
import { PHONE, renderDecisions } from "../testUtils";
import { PREPARE_NEEDS_RUNNER } from "./AskQuestionDialog";
import { DecisionsDialogs } from "./DecisionsDialogs";

const QUESTION = "Is the testnet reset on the 12th?";

async function openForm(options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(<DecisionsDialogs />, options);
  act(() => rendered.decisions.getState().setDialog({ kind: "askQuestion" }));
  const form = await screen.findByRole("dialog", { name: "Ask a question" });
  return { ...rendered, form, user: userEvent.setup() };
}

/** The same form, on a computer that carries out decisions. */
async function openWithRunner(options: Parameters<typeof renderDecisions>[1] = {}) {
  const api = options.api ?? createMockDecisionsApi({ latencyMs: 0 });
  await api.setRunnerSettings({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false });
  return openForm({ ...options, api });
}

/** The "Whom" list, once the people and the teams have arrived. */
async function whom(form: HTMLElement) {
  const select = within(form).getByRole("combobox", { name: "Whom" });
  await waitFor(() => expect(within(select).getAllByRole("option").length).toBeGreaterThan(1));
  return select;
}

/** The switch. Its name ends with its state in words, as the runner's switch in Settings does. */
const prepareSwitch = (form: HTMLElement) => within(form).getByRole("switch", { name: /^Have an agent prepare it as a decision (On|Off)$/ });

describe("the ask-a-question form", () => {
  it("should ask a person from the people list and open the question", async () => {
    const { user, form, api, app, decisions } = await openForm();
    const send = vi.spyOn(api, "fileQuestion");
    const f = within(form);
    // The people who may sign in, without the viewer, then the teams, each with whoever answers for it.
    const of = await whom(form);
    expect(within(of).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Choose a person or a team",
      "lklimek",
      "shumkov",
      "octo-dev",
      "ana",
      "bruno",
      "petra",
      "the mobile team (lklimek)",
      "the platform-sdk team (shumkov)",
    ]);
    expect(within(of).getAllByRole("group").map((g) => g.getAttribute("label"))).toEqual(["People", "Teams"]);
    expect(of).toHaveAccessibleDescription("A question for a team goes to its lead, so it always waits on someone with a name.");

    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(of, "person:lklimek");
    await user.type(f.getByRole("textbox", { name: /^Context/ }), "The faucet has to be refilled first.");
    await user.type(f.getByRole("combobox", { name: /^Project/ }), "dashpay/platform");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    expect(send).toHaveBeenCalledTimes(1);
    const request = send.mock.calls[0][0];
    expect(request.key).toMatch(/^ui-/);
    expect(request.question).toEqual({
      question: QUESTION,
      context: "The faucet has to be refilled first.",
      askedOf: { kind: "person", login: "lklimek" },
      choices: [],
      project: "dashpay/platform",
      blocks: [],
      threads: [],
    });
    // It opens, with the Questions list to go back to.
    expect(app.getState().decisionScreen).toEqual({ kind: "question", id: "Q-8", back: { kind: "questions" } });
    expect(decisions.getState().questions["Q-8"]).toMatchObject({ waitsOn: "lklimek", needsMe: false });
  });

  it("should ask a team from the teams list", async () => {
    const { user, form, api, decisions } = await openForm();
    const send = vi.spyOn(api, "fileQuestion");
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(await whom(form), "team:mobile");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send.mock.calls[0][0].question.askedOf).toEqual({ kind: "team", team: "mobile" });
    // The store filled in who answers: the team's lead.
    expect(decisions.getState().questions["Q-8"].question.askedOf).toEqual({ kind: "team", team: "mobile", answers: "lklimek" });
  });

  it("should fill Yes and No with one press, and add and remove other answers to pick from", async () => {
    const { user, form, api } = await openForm();
    const send = vi.spyOn(api, "fileQuestion");
    const f = within(form);
    const choices = within(f.getByRole("group", { name: /^Answers to pick from/ }));
    expect(choices.queryAllByRole("textbox")).toEqual([]);
    await user.click(choices.getByRole("button", { name: "Yes / No" }));
    expect(choices.getAllByRole("textbox").map((t) => (t as HTMLInputElement).value)).toEqual(["Yes", "No"]);
    await user.click(choices.getByRole("button", { name: "Add an answer" }));
    await user.type(choices.getByRole("textbox", { name: "Answer 3" }), "Not decided yet");
    await user.click(choices.getByRole("button", { name: "Add an answer" }));
    await user.type(choices.getByRole("textbox", { name: "Answer 4" }), "Ask Ivan");
    await user.click(choices.getByRole("button", { name: "Remove answer 4" }));
    // One left empty is not sent.
    await user.click(choices.getByRole("button", { name: "Add an answer" }));

    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(await whom(form), "person:shumkov");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send.mock.calls[0][0].question.choices).toEqual(["Yes", "No", "Not decided yet"]);
  });

  it("should add what waits on the answer, and the threads to tell", async () => {
    const { user, form, api } = await openForm();
    const send = vi.spyOn(api, "fileQuestion");
    const f = within(form);
    const waits = within(f.getByRole("group", { name: "What waits on the answer" }));
    await user.selectOptions(waits.getByRole("combobox", { name: "What kind" }), "pullRequest");
    await user.type(waits.getByRole("textbox", { name: "Pull request" }), "dashpay/platform#6101{Enter}");
    await user.selectOptions(waits.getByRole("combobox", { name: "What kind" }), "decision");
    await user.type(waits.getByRole("textbox", { name: "Decision" }), "d-15");
    await user.click(waits.getByRole("button", { name: "Add" }));

    const threads = within(f.getByRole("group", { name: /^Threads to tell/ }));
    await user.type(threads.getByRole("textbox", { name: "Thread id" }), "two words");
    await user.click(threads.getByRole("button", { name: "Add thread" }));
    expect(threads.getByText("A thread id has no spaces and no slash. Copy it from T3 Code.")).toBeInTheDocument();
    await user.clear(threads.getByRole("textbox", { name: "Thread id" }));
    await user.type(threads.getByRole("textbox", { name: "Thread id" }), "thr_wallet{Enter}");
    await user.type(threads.getByRole("textbox", { name: "Thread id" }), "thr_sdk");
    await user.click(threads.getByRole("button", { name: "Add thread" }));
    await user.click(threads.getByRole("button", { name: "Remove thread thr_sdk" }));

    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(await whom(form), "person:shumkov");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(send.mock.calls[0][0].question).toMatchObject({
      blocks: [
        { kind: "pullRequest", repo: "dashpay/platform", number: 6101 },
        { kind: "decision", decision: "D-15" },
      ],
      threads: ["thr_wallet"],
    });
  });

  it("should show each problem the backend returns beside the field it names", async () => {
    const { user, form, app, api } = await openForm();
    const f = within(form);
    const of = await whom(form);
    // Not a question, two answers the same, a decision the register does not
    // hold, and the person chosen is taken off the list before it is asked.
    await user.type(f.getByRole("textbox", { name: "Question" }), "Reset the testnet");
    await user.selectOptions(of, "person:lklimek");
    await api.removePerson("lklimek");
    const choices = within(f.getByRole("group", { name: /^Answers to pick from/ }));
    await user.click(choices.getByRole("button", { name: "Yes / No" }));
    await user.click(choices.getByRole("button", { name: "Add an answer" }));
    await user.type(choices.getByRole("textbox", { name: "Answer 3" }), "yes");
    const waits = within(f.getByRole("group", { name: "What waits on the answer" }));
    await user.selectOptions(waits.getByRole("combobox", { name: "What kind" }), "decision");
    await user.type(waits.getByRole("textbox", { name: "Decision" }), "D-999{Enter}");
    await user.click(f.getByRole("button", { name: "Ask the question" }));

    const question = f.getByRole("textbox", { name: "Question" });
    await waitFor(() => expect(question).toHaveAttribute("aria-invalid", "true"));
    expect(question).toHaveAccessibleDescription("The question must end in a question mark.");
    expect(of).toHaveAttribute("aria-invalid", "true");
    expect(of).toHaveAccessibleDescription(/lklimek is not on the list of people who may sign in, so could never answer\.$/);
    const third = choices.getByRole("textbox", { name: "Answer 3" });
    expect(third).toHaveAttribute("aria-invalid", "true");
    expect(third).toHaveAccessibleDescription('"yes" is listed twice.');
    expect(waits.getAllByRole("listitem")[0]).toHaveTextContent("There is no decision D-999.");
    expect(f.getByRole("alert")).toHaveTextContent("4 things need fixing; each is marked above.");
    // Nothing was asked, and the form stays open to be fixed.
    expect(app.getState().decisionScreen).toBeNull();

    await user.type(question, "?");
    await user.selectOptions(of, "person:shumkov");
    await user.click(choices.getByRole("button", { name: "Remove answer 3" }));
    await user.click(waits.getByRole("button", { name: "Remove Decision D-999" }));
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("should ask for whom before anything is sent", async () => {
    const { user, form, api } = await openForm();
    const send = vi.spyOn(api, "fileQuestion");
    const f = within(form);
    await whom(form);
    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    expect(f.getByRole("combobox", { name: "Whom" })).toHaveAccessibleDescription(/Choose whom to ask: a person or a team\.$/);
    expect(send).not.toHaveBeenCalled();
  });

  it("should list a problem that names no field of the form above the buttons", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    api.fileQuestion = async () => {
      throw new DecisionsError({
        code: "invalid_input",
        message: "key: This key has already filed something else. Use a new key for a question.",
        problems: [{ field: "key", message: "This key has already filed something else. Use a new key for a question." }],
      });
    };
    const { user, form } = await openForm({ api });
    await user.selectOptions(await whom(form), "person:lklimek");
    await user.click(within(form).getByRole("button", { name: "Ask the question" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent("This key has already filed something else.");
  });

  it("should send the same key again when it is tried twice from one form", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const real = api.fileQuestion.bind(api);
    const keys: string[] = [];
    let fail = true;
    api.fileQuestion = async (request) => {
      keys.push(request.key);
      if (fail) {
        fail = false;
        throw new DecisionsError({ code: "rate_limited", message: "Too many calls. Try again in a moment." });
      }
      return real(request);
    };
    const { user, form } = await openForm({ api });
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(await whom(form), "person:lklimek");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    expect(await f.findByRole("alert")).toHaveTextContent("Too many calls. Try again in a moment.");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(keys).toHaveLength(2);
    expect(keys[0]).toBe(keys[1]);
  });

  it("should say in one line that questions need the team's service", async () => {
    const { form } = await openForm({ mock: { state: "unreachable" } });
    expect(await within(form).findByRole("status")).toHaveTextContent(QUESTIONS_NEED_SERVICE);
    // Neither list arrives, so there is nobody to choose.
    const of = within(form).getByRole("combobox", { name: "Whom" });
    await waitFor(() => expect(within(of).getAllByRole("option").map((o) => o.textContent)).toEqual(["Choose a person or a team"]));
    expect(within(form).queryByRole("alert")).toBeNull();
  });

  it("should say the same when the service goes away before it is asked, and keep the form", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    api.fileQuestion = async () => {
      throw new DecisionsError({ code: "unavailable", message: "The decisions service could not be reached. Check your connection and try again." });
    };
    const { user, form } = await openForm({ api });
    const f = within(form);
    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(await whom(form), "person:lklimek");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    expect(await f.findByRole("alert")).toHaveTextContent(QUESTIONS_NEED_SERVICE);
    expect(f.getByRole("textbox", { name: "Question" })).toHaveValue(QUESTION);
  });

  it("should be the same form in a sheet on a phone, without what acts in T3 Code", async () => {
    const { user, form, app } = await openForm({ appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    const f = within(form);
    // No switch to have an agent prepare it, and no threads to tell.
    await waitFor(() => expect(f.queryByRole("switch")).toBeNull());
    expect(f.queryByRole("group", { name: /^Threads to tell/ })).toBeNull();
    expect(f.getByRole("group", { name: /^Answers to pick from/ })).toBeInTheDocument();
    await user.type(f.getByRole("textbox", { name: "Question" }), QUESTION);
    await user.selectOptions(await whom(form), "person:lklimek");
    await user.click(f.getByRole("button", { name: "Ask the question" }));
    await waitFor(() => expect(app.getState().decisionScreen).toMatchObject({ kind: "question", id: "Q-8" }));
  });
});

describe("the switch to have an agent prepare it as a decision", () => {
  it("should be shown but not usable, with one sentence saying why, while this computer does not carry out decisions", async () => {
    const { user, form, api } = await openForm();
    const prepare = vi.spyOn(api, "prepareQuestion");
    const toggle = prepareSwitch(form);
    await waitFor(() => expect(toggle).toHaveAccessibleDescription(PREPARE_NEEDS_RUNNER));
    expect(PREPARE_NEEDS_RUNNER).toBe("Turn on “This computer carries out decisions” in the Decisions settings to use this.");
    expect(toggle).toBeDisabled();
    expect(toggle).not.toBeChecked();
    // It says its state in words, and the form is the plain one.
    expect(toggle.closest("label")).toHaveTextContent("Off");
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(within(form).getByRole("button", { name: "Ask the question" })).toBeInTheDocument();
    expect(prepare).not.toHaveBeenCalled();
  });

  it("should call the prepare command with the switch on, ask no question, and say that a thread is preparing it", async () => {
    const { user, form, api, app } = await openWithRunner();
    const prepare = vi.spyOn(api, "prepareQuestion");
    const ask = vi.spyOn(api, "fileQuestion");
    const f = within(form);
    const toggle = prepareSwitch(form);
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).toHaveAccessibleDescription(/^No question is asked\. This computer starts one T3 Code thread/);
    const of = await whom(form);
    await user.click(toggle);
    expect(toggle).toBeChecked();
    expect(toggle.closest("label")).toHaveTextContent("On");
    // A decision has one decider: a team is not offered, and neither are answers to pick or threads to tell.
    expect(within(of).getAllByRole("group").map((g) => g.getAttribute("label"))).toEqual(["People"]);
    expect(within(of).getAllByRole("option")[0]).toHaveTextContent("Choose a person");
    expect(f.queryByRole("group", { name: /^Answers to pick from/ })).toBeNull();
    expect(f.queryByRole("group", { name: /^Threads to tell/ })).toBeNull();

    await user.type(f.getByRole("textbox", { name: "Question" }), "Are we using ML-DSA-44 for voting keys?");
    await user.selectOptions(of, "person:lklimek");
    await user.type(f.getByRole("textbox", { name: /^Context/ }), "The wallet has to know the key size.");
    await user.type(f.getByRole("combobox", { name: "Project" }), "dashpay/platform");
    const waits = within(f.getByRole("group", { name: "What waits on the answer" }));
    await user.selectOptions(waits.getByRole("combobox", { name: "What kind" }), "pullRequest");
    await user.type(waits.getByRole("textbox", { name: "Pull request" }), "dashpay/platform#6101{Enter}");
    await user.click(f.getByRole("button", { name: "Have it prepared" }));

    const said = await screen.findByRole("status");
    expect(said).toHaveTextContent("A thread is preparing it. It will arrive as a decision for lklimek.");
    expect(prepare).toHaveBeenCalledTimes(1);
    expect(prepare).toHaveBeenCalledWith({
      question: "Are we using ML-DSA-44 for voting keys?",
      context: "The wallet has to know the key size.",
      askedOf: "lklimek",
      project: "dashpay/platform",
      blocks: [{ kind: "pullRequest", repo: "dashpay/platform", number: 6101 }],
    });
    // No question record was filed, and no page opened.
    expect(ask).not.toHaveBeenCalled();
    expect(app.getState().decisionScreen).toBeNull();
    expect((await api.questions({ show: "all" })).items).toHaveLength(7);
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("should need a project and a person before anything is started", async () => {
    const { user, form, api } = await openWithRunner();
    const prepare = vi.spyOn(api, "prepareQuestion");
    const f = within(form);
    const toggle = prepareSwitch(form);
    await waitFor(() => expect(toggle).toBeEnabled());
    const of = await whom(form);
    // A team chosen before the switch was turned on is dropped: a decision has one decider.
    await user.selectOptions(of, "team:mobile");
    await user.click(toggle);
    expect(of).toHaveValue("");
    await user.type(f.getByRole("textbox", { name: "Question" }), "Are we using ML-DSA-44 for voting keys?");
    await user.click(f.getByRole("button", { name: "Have it prepared" }));
    expect(of).toHaveAccessibleDescription(/Choose whom to ask\. A prepared decision is for one person\.$/);
    expect(f.getByRole("combobox", { name: "Project" })).toHaveAccessibleDescription("Name the project. The thread reads its code.");
    expect(prepare).not.toHaveBeenCalled();
  });

  it("should show a refusal of the prepare command beside the field it names, and keep the form", async () => {
    const { user, form, api } = await openWithRunner();
    const f = within(form);
    const toggle = prepareSwitch(form);
    await waitFor(() => expect(toggle).toBeEnabled());
    await user.click(toggle);
    await user.type(f.getByRole("textbox", { name: "Question" }), "Are we using ML-DSA-44 for voting keys?");
    await user.selectOptions(await whom(form), "person:lklimek");
    // No T3 Code project on this computer is a clone of that repository.
    const project = f.getByRole("combobox", { name: "Project" });
    await user.type(project, "dashpay/grovedb");
    await user.click(f.getByRole("button", { name: "Have it prepared" }));
    await waitFor(() => expect(project).toHaveAttribute("aria-invalid", "true"));
    expect(project).toHaveAccessibleDescription("No T3 Code project on this computer is a clone of dashpay/grovedb, so there is nowhere to start the thread.");
    expect(screen.queryByText(/A thread is preparing it/)).toBeNull();

    // The day's allowance is used up: said in one line above the buttons.
    api.prepareQuestion = async () => {
      throw new DecisionsError({ code: "rate_limited", message: "Today's limit of 5 started threads is reached." });
    };
    await user.clear(project);
    await user.type(project, "dashpay/platform");
    await user.click(f.getByRole("button", { name: "Have it prepared" }));
    expect(await f.findByRole("alert")).toHaveTextContent("Today's limit of 5 started threads is reached.");
    expect(f.getByRole("textbox", { name: "Question" })).toHaveValue("Are we using ML-DSA-44 for voting keys?");
  });
});
