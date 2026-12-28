import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DecisionsError } from "../api";
import { createMockDecisionsApi, MOCK_OTHER_COMPUTER, MOCK_T3_PROJECTS } from "../mock/mockApi";
import { EXPECTATIONS } from "../nav";
import { PHONE, renderDecisions } from "../testUtils";
import type { TaskExpectationRequest } from "../types";
import { DecisionsArea } from "./DecisionsArea";
import { DecisionsDialogs } from "./DecisionsDialogs";
import { TASK_NEEDS_RUNNER, TASK_STARTED, folderName, projectLabel, projectOptions, startedText, suggestedProject } from "./TaskAgent";

const RUNNER_ON = { enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false };
const PLATFORM = "/Users/sam/src/platform";

async function open(id: string, options: Parameters<typeof renderDecisions>[1] = {}) {
  const rendered = await renderDecisions(
    <>
      <DecisionsArea />
      <DecisionsDialogs />
    </>,
    { screen: { kind: "expectation", id, back: EXPECTATIONS }, ...options },
  );
  await screen.findByRole("heading", { level: 2 });
  return { ...rendered, user: userEvent.setup() };
}

/** The same page, on a computer that carries out decisions. */
async function openWithRunner(id: string, options: Parameters<typeof renderDecisions>[1] = {}) {
  const api = options.api ?? createMockDecisionsApi({ latencyMs: 0 });
  await api.setRunnerSettings(RUNNER_ON);
  return open(id, { ...options, api });
}

const section = () => screen.findByRole("region", { name: "Agent" });
async function openForm(user: ReturnType<typeof userEvent.setup>) {
  await user.click(within(await section()).getByRole("button", { name: "Task an agent" }));
  return screen.findByRole("dialog", { name: "Task an agent with E-7" });
}

describe("the agent section of an expectation's page", () => {
  it("should offer to task an agent with an open expectation that is expected of the viewer", async () => {
    await open("E-7");
    const agent = await section();
    expect(agent).toHaveTextContent("Have a T3 Code thread work on it. It can report it as done for you.");
    expect(within(agent).getByRole("button", { name: "Task an agent" })).toHaveAttribute("aria-haspopup", "dialog");
    // It is no move: "Your move" holds what the backend offers, and nothing else.
    const moves = within(screen.getByRole("region", { name: "Your move" })).getAllByRole("button");
    expect(moves.map((b) => b.textContent)).not.toContain("Task an agent");
  });

  // The viewer expects E-1 of the mobile team; E-6 was met.
  it.each(["E-1", "E-6"])("should not offer it for %s, which is someone else's to do or is closed", async (id) => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const read = vi.spyOn(api, "expectationTasking");
    await open(id, { api });
    expect(screen.queryByRole("region", { name: "Agent" })).toBeNull();
    expect(read).not.toHaveBeenCalled();
  });

  it("should not offer it on a phone", async () => {
    const phone = createMockDecisionsApi({ latencyMs: 0 });
    const onPhone = vi.spyOn(phone, "expectationTasking");
    const { app } = await open("E-7", { api: phone, appInfo: PHONE });
    await waitFor(() => expect(app.getState().appInfo.platform).toBe("phone"));
    expect(screen.queryByRole("region", { name: "Agent" })).toBeNull();
    expect(onPhone).not.toHaveBeenCalled();
  });

  it("should not offer it on the service's own web page", async () => {
    const web = createMockDecisionsApi({ latencyMs: 0, mode: "web" });
    const onWeb = vi.spyOn(web, "expectationTasking");
    await open("E-7", { api: web, mock: { mode: "web" } });
    expect(screen.getByRole("region", { name: "Your move" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Agent" })).toBeNull();
    expect(onWeb).not.toHaveBeenCalled();
  });

  it("should not offer it where T3 Code is not installed", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0, t3Installed: false });
    const read = vi.spyOn(api, "expectationTasking");
    await open("E-7", { api });
    await waitFor(() => expect(read).toHaveBeenCalledWith("E-7"));
    await read.mock.results[0].value;
    expect(screen.queryByRole("region", { name: "Agent" })).toBeNull();
  });
});

describe("the form of Task an agent", () => {
  it("should start on the project of the expectation's repository and list every T3 Code project", async () => {
    const { user } = await openWithRunner("E-7");
    const form = within(await openForm(user));
    expect(form.getByText("The identity key cap change is ready to merge.")).toBeInTheDocument();
    // What the thread may do in the viewer's name is said before it is started.
    expect(screen.getByRole("dialog", { name: "Task an agent with E-7" })).toHaveAccessibleDescription(
      /may make your moves on this expectation: report it as done, offer another date, agree, ask or say why\. It never declines for you\.$/,
    );
    const project = form.getByRole("combobox", { name: "T3 Code project" });
    expect(project).toHaveValue(`thisComputer:${PLATFORM}`);
    // With one computer to choose from the list is not grouped.
    expect(within(project).queryByRole("group")).toBeNull();
    expect(within(project).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "Choose a project",
      "dashpay/platform (/Users/sam/src/platform)",
      "dashpay/pr-status-viewer (/Users/sam/src/pr-status-viewer)",
      "/Users/sam/src/scratch",
    ]);
    expect(project).toHaveAccessibleDescription("The thread gets a new worktree of this project, from its default branch.");
    expect(form.getByRole("button", { name: "Start thread" })).toBeEnabled();
  });

  it("should start one thread in the chosen project with the note, say so, and list the thread on the page", async () => {
    const { user, api } = await openWithRunner("E-7");
    const start = vi.spyOn(api, "taskExpectation");
    const move = vi.spyOn(api, "moveExpectation");
    const dialog = await openForm(user);
    const form = within(dialog);
    await user.selectOptions(form.getByRole("combobox", { name: "T3 Code project" }), "thisComputer:/Users/sam/src/pr-status-viewer");
    await user.type(form.getByRole("textbox", { name: /^Note for the agent/ }), "  Rebase it first. ");
    await user.click(form.getByRole("button", { name: "Start thread" }));

    expect(await screen.findByRole("status")).toHaveTextContent(TASK_STARTED);
    expect(start).toHaveBeenCalledTimes(1);
    expect(start).toHaveBeenCalledWith({ id: "E-7", on: "thisComputer", project: "/Users/sam/src/pr-status-viewer", note: "Rebase it first." });
    // Starting a thread is itself no move on the expectation.
    expect(move).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "Close" }));
    const agent = await section();
    await waitFor(() => expect(agent).toHaveTextContent("Thread thr_task_1 was started just now in pr-status-viewer."));
    // Another one can be started, and the form says that it is another.
    await user.click(within(agent).getByRole("button", { name: "Task an agent" }));
    const again = within(await screen.findByRole("dialog", { name: "Task an agent with E-7" }));
    expect(again.getByRole("note")).toHaveTextContent("A thread was already started for this from this computer. This starts another one.");
    expect(again.getByRole("button", { name: "Start another thread" })).toBeEnabled();
  });

  it("should not be usable, with one sentence saying why, while this computer does not carry out decisions", async () => {
    const { user, api } = await open("E-7");
    const start = vi.spyOn(api, "taskExpectation");
    const form = within(await openForm(user));
    const button = form.getByRole("button", { name: "Start thread" });
    await waitFor(() => expect(button).toHaveAccessibleDescription(TASK_NEEDS_RUNNER));
    expect(TASK_NEEDS_RUNNER).toBe("Turn on “This computer carries out decisions” in the Decisions settings to start a thread.");
    expect(button).toBeDisabled();
    expect(start).not.toHaveBeenCalled();
  });

  it("should ask for a project when none is chosen, and send nothing", async () => {
    const { user, api } = await openWithRunner("E-7");
    const start = vi.spyOn(api, "taskExpectation");
    const form = within(await openForm(user));
    const project = form.getByRole("combobox", { name: "T3 Code project" });
    await user.selectOptions(project, "");
    await user.click(form.getByRole("button", { name: "Start thread" }));
    expect(project).toBeInvalid();
    expect(project).toHaveAccessibleDescription(/Choose the project to start the thread in\.$/);
    expect(start).not.toHaveBeenCalled();
  });

  it("should show the backend's problems beside their fields, and a refusal as it is said", async () => {
    const { user, api } = await openWithRunner("E-7");
    const start = vi.spyOn(api, "taskExpectation");
    start.mockRejectedValueOnce(
      new DecisionsError({
        code: "invalid_input",
        message: "What was sent is not acceptable.",
        problems: [
          { field: "project", message: "Choose one of T3 Code's projects on this computer." },
          { field: "note", message: "The note is longer than 4000 characters." },
        ],
      }),
    );
    const form = within(await openForm(user));
    const button = form.getByRole("button", { name: "Start thread" });
    await user.click(button);
    await waitFor(() => expect(form.getByRole("combobox", { name: "T3 Code project" })).toHaveAccessibleDescription(/Choose one of T3 Code's projects on this computer\.$/));
    expect(form.getByRole("textbox", { name: /^Note for the agent/ })).toHaveAccessibleDescription(/The note is longer than 4000 characters\.$/);
    expect(form.queryByRole("alert")).toBeNull();

    start.mockRejectedValueOnce(new DecisionsError({ code: "rate_limited", message: "Today's limit of 5 started threads is reached." }));
    await user.click(button);
    expect(await form.findByRole("alert")).toHaveTextContent("Today's limit of 5 started threads is reached.");
    // The form stays, to be sent again.
    expect(button).toBeEnabled();
  });
});

describe("the mock's rules for tasking an agent", () => {
  it("should refuse as the runner does", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const request: TaskExpectationRequest = { id: "E-7", on: "thisComputer", project: PLATFORM, note: "" };
    await expect(api.taskExpectation(request)).rejects.toMatchObject({ code: "not_allowed", message: expect.stringContaining("This computer carries out decisions") });
    await api.setRunnerSettings({ ...RUNNER_ON, maxStartsPerDay: 1 });
    await expect(api.taskExpectation({ ...request, id: "E-1" })).rejects.toMatchObject({
      code: "not_allowed",
      message: "E-1 is expected of the mobile team (lklimek), so it is theirs to task an agent with.",
    });
    await expect(api.taskExpectation({ ...request, id: "E-6" })).rejects.toMatchObject({ code: "invalid_transition" });
    await expect(api.taskExpectation({ ...request, project: "/tmp/elsewhere" })).rejects.toMatchObject({
      code: "invalid_input",
      problems: [{ field: "project", message: "Choose one of T3 Code's projects on this computer." }],
    });
    expect(await api.taskExpectation(request)).toEqual({ thread: "thr_task_1" });
    await expect(api.taskExpectation(request)).rejects.toMatchObject({ code: "rate_limited", message: "Today's limit of 1 started threads is reached." });
    expect(await api.expectationTasking("E-7")).toMatchObject({ projects: MOCK_T3_PROJECTS, other: null, started: [{ thread: "thr_task_1", project: PLATFORM, environment: null }] });
    // Nothing is started on another computer that is not connected.
    await expect(api.taskExpectation({ ...request, on: "otherComputer", project: MOCK_OTHER_COMPUTER.projects[0].id })).rejects.toMatchObject({
      code: "unavailable",
      message: "PR Status is not connected to T3 Code on another computer with a sign-in that can start threads.",
    });
    // The web page never acts in T3 Code.
    const web = createMockDecisionsApi({ latencyMs: 0, mode: "web" });
    await expect(web.expectationTasking("E-7")).rejects.toMatchObject({ code: "not_allowed" });
    await expect(web.taskExpectation(request)).rejects.toMatchObject({ code: "not_allowed" });
  });
});

describe("Task an agent with T3 Code on another computer", () => {
  const STUDIO_PLATFORM = MOCK_OTHER_COMPUTER.projects[0].id;

  it("should group the projects by computer, and still start on this computer's clone", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0, otherComputer: true });
    const { user } = await openWithRunner("E-7", { api });
    const form = within(await openForm(user));
    const project = form.getByRole("combobox", { name: "T3 Code project" });
    expect(within(project).getAllByRole("group").map((g) => g.getAttribute("label"))).toEqual(["This computer", "Sam's Mac Studio"]);
    expect(within(within(project).getByRole("group", { name: "Sam's Mac Studio" })).getAllByRole("option").map((o) => o.textContent)).toEqual([
      "dashpay/platform (/Users/sam/src/platform)",
      "dashpay/infra (/Users/sam/src/infra)",
    ]);
    // Both computers have a clone of dashpay/platform: this one's comes first.
    expect(project).toHaveValue(`thisComputer:${PLATFORM}`);
    expect(project).toHaveAccessibleDescription("The thread gets a new worktree of this project, from its default branch.");
  });

  it("should start the thread there, say where it runs, and list it with the computer's name", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0, otherComputer: true });
    const { user } = await openWithRunner("E-7", { api });
    const start = vi.spyOn(api, "taskExpectation");
    const form = within(await openForm(user));
    const project = form.getByRole("combobox", { name: "T3 Code project" });
    await user.selectOptions(project, `otherComputer:${STUDIO_PLATFORM}`);
    expect(project).toHaveAccessibleDescription(
      "The thread runs on Sam's Mac Studio, in a new worktree of this project. The level you approved PR Status at there is the most it may do.",
    );
    await user.click(form.getByRole("button", { name: "Start thread" }));
    expect(await screen.findByRole("status")).toHaveTextContent(`${TASK_STARTED} It runs on Sam's Mac Studio.`);
    expect(start).toHaveBeenCalledWith({ id: "E-7", on: "otherComputer", project: STUDIO_PLATFORM, note: "" });
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(async () => expect(await section()).toHaveTextContent("Thread thr_task_1 was started just now in platform on Sam's Mac Studio."));
  });

  it("should offer it where only the other computer has T3 Code", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0, t3Installed: false, otherComputer: true });
    const { user } = await openWithRunner("E-7", { api });
    const form = within(await openForm(user));
    const project = form.getByRole("combobox", { name: "T3 Code project" });
    expect(within(project).getAllByRole("group").map((g) => g.getAttribute("label"))).toEqual(["Sam's Mac Studio"]);
    expect(project).toHaveValue(`otherComputer:${STUDIO_PLATFORM}`);
  });

  it("should say why the other computer is not offered when its projects could not be read", async () => {
    const message = "It did not answer. Check that the computer is awake and T3 Code is running.";
    const api = createMockDecisionsApi({ latencyMs: 0, otherComputer: { label: "Sam's Mac Studio", projects: [], message } });
    const { user } = await openWithRunner("E-7", { api });
    const form = within(await openForm(user));
    const project = form.getByRole("combobox", { name: "T3 Code project" });
    expect(within(project).queryByRole("group")).toBeNull();
    expect(form.getByRole("note")).toHaveTextContent(`Sam's Mac Studio is not offered: ${message}`);
    // The mock refuses a start there the way the runner does.
    await expect(api.taskExpectation({ id: "E-7", on: "otherComputer", project: "x", note: "" })).rejects.toMatchObject({
      code: "unavailable",
      message: `Sam's Mac Studio cannot be asked now. ${message}`,
    });
  });

  it("should refuse, in the mock as in the runner, a project the other computer does not list", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0, otherComputer: true });
    await api.setRunnerSettings(RUNNER_ON);
    await expect(api.taskExpectation({ id: "E-7", on: "otherComputer", project: PLATFORM, note: "" })).rejects.toMatchObject({
      code: "invalid_input",
      problems: [{ field: "project", message: "Choose one of T3 Code's projects on Sam's Mac Studio." }],
    });
    expect(await api.taskExpectation({ id: "E-7", on: "otherComputer", project: STUDIO_PLATFORM, note: "" })).toEqual({ thread: "thr_task_1" });
    expect((await api.expectationTasking("E-7")).started).toMatchObject([{ thread: "thr_task_1", project: "/Users/sam/src/platform", environment: "Sam's Mac Studio" }]);
  });
});

describe("the words of Task an agent", () => {
  const options = projectOptions({ projects: [...MOCK_T3_PROJECTS], other: MOCK_OTHER_COMPUTER });

  it("should list this computer's projects first, each named by where it is", () => {
    expect(options.map((o) => o.value)).toEqual([
      "thisComputer:/Users/sam/src/platform",
      "thisComputer:/Users/sam/src/pr-status-viewer",
      "thisComputer:/Users/sam/src/scratch",
      "otherComputer:7c1d2e3f-0000-4000-8000-000000000001",
      "otherComputer:7c1d2e3f-0000-4000-8000-000000000002",
    ]);
    expect(options[3]).toEqual({
      on: "otherComputer",
      project: "7c1d2e3f-0000-4000-8000-000000000001",
      value: "otherComputer:7c1d2e3f-0000-4000-8000-000000000001",
      label: "dashpay/platform (/Users/sam/src/platform)",
      repo: "dashpay/platform",
    });
    expect(projectOptions({ projects: null, other: null })).toEqual([]);
  });

  it("should suggest the project of the expectation's repository, then of what it is about, then the only one", () => {
    expect(suggestedProject({ project: "Dashpay/Platform", about: [] }, options)).toBe(`thisComputer:${PLATFORM}`);
    // Only the other computer has a clone of dashpay/infra.
    expect(suggestedProject({ project: "dashpay/infra", about: [] }, options)).toBe("otherComputer:7c1d2e3f-0000-4000-8000-000000000002");
    expect(suggestedProject({ project: "dashpay/grovedb", about: [{ kind: "pullRequest", repo: "dashpay/pr-status-viewer", number: 4 }] }, options)).toBe(
      "thisComputer:/Users/sam/src/pr-status-viewer",
    );
    expect(suggestedProject({ project: null, about: [{ kind: "decision", decision: "D-50" }] }, options)).toBe("");
    expect(suggestedProject({ project: null, about: [] }, projectOptions({ projects: [{ root: "/src/only", repo: null }], other: null }))).toBe("thisComputer:/src/only");
    expect(suggestedProject({ project: "dashpay/platform", about: [] }, [])).toBe("");
  });

  it("should name a project by its repository and folder, and a started thread in one sentence", () => {
    expect(projectLabel({ root: PLATFORM, repo: "dashpay/platform" })).toBe("dashpay/platform (/Users/sam/src/platform)");
    expect(projectLabel({ root: "/Users/sam/src/scratch", repo: null })).toBe("/Users/sam/src/scratch");
    expect(folderName("/Users/sam/src/platform/")).toBe("platform");
    expect(folderName("C:\\src\\platform")).toBe("platform");
    const now = Date.parse("2026-12-28T10:00:00Z");
    expect(startedText({ thread: "thr_1", project: PLATFORM, environment: null, startedAt: "2026-12-28T09:50:00Z" }, now)).toBe("Thread thr_1 was started 10 min ago in platform.");
    expect(startedText({ thread: "thr_2", project: PLATFORM, environment: "Sam's Mac Studio", startedAt: "2026-12-28T09:50:00Z" }, now)).toBe(
      "Thread thr_2 was started 10 min ago in platform on Sam's Mac Studio.",
    );
    expect(startedText({ thread: null, project: PLATFORM, environment: null, startedAt: "2026-12-28T07:00:00Z" }, now)).toBe(
      "A thread may have been started 3 h ago in platform. Look in T3 Code before you start another.",
    );
    expect(startedText({ thread: null, project: PLATFORM, environment: "Sam's Mac Studio", startedAt: "2026-12-28T07:00:00Z" }, now)).toBe(
      "A thread may have been started 3 h ago in platform on Sam's Mac Studio. Look in T3 Code there before you start another.",
    );
  });
});
