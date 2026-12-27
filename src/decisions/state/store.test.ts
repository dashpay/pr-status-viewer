import { describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { render, screen } from "@testing-library/react";
import { DecisionsError } from "../api";
import { createMockDecisionsApi } from "../mock/mockApi";
import {
  CHANGED_NOTICE,
  EPIC_CHANGED_NOTICE,
  EXPECTATION_CHANGED_NOTICE,
  EXPECTATIONS_NEED_SERVICE,
  MEETING_CHANGED_NOTICE,
  MEETINGS_NEED_SERVICE,
  QUESTION_CHANGED_NOTICE,
  QUESTIONS_NEED_SERVICE,
  ROADMAP_NEEDS_SERVICE,
  createDecisionsStore,
  dayBound,
  needsTheService,
  useDecisions,
} from "./store";

async function loaded(options: Parameters<typeof createMockDecisionsApi>[0] = {}) {
  const api = createMockDecisionsApi({ latencyMs: 0, ...options });
  const store = createDecisionsStore(api, { mode: options.mode ?? "app" });
  const stop = await store.getState().init();
  // The inbox and the runner settings load a turn later.
  await new Promise((r) => setTimeout(r, 0));
  return { api, store, stop };
}

describe("the categories' \"What's left?\" runs", () => {
  it("should read them once more when a run changes while a read is out", async () => {
    const { api, store } = await loaded();
    const real = api.roadmapRuns.bind(api);
    const reads: (() => void)[] = [];
    const roadmapRuns = vi.spyOn(api, "roadmapRuns").mockImplementation(async (query) => {
      // Held until the test lets it go; then answered as the service is now.
      await new Promise<void>((go) => reads.push(go));
      return real(query);
    });
    const first = store.getState().loadCategoryRuns();
    await vi.waitFor(() => expect(reads).toHaveLength(1));
    // Every heading asks again at once: still one read.
    void store.getState().loadCategoryRuns();
    expect(roadmapRuns).toHaveBeenCalledTimes(1);
    // A run is asked for while the read is out, and its change arrives.
    await api.askRoadmapRun({ kind: "whatsLeft", scope: { kind: "category", category: "pqai" } });
    store.setState({ roadmapRunChanges: store.getState().roadmapRunChanges + 1 });
    void store.getState().loadCategoryRuns();
    reads[0]();
    await vi.waitFor(() => expect(reads).toHaveLength(2));
    reads[1]();
    await first;
    expect(roadmapRuns).toHaveBeenCalledTimes(2);
    expect(store.getState().roadmapRuns["category:pqai"].runs?.latest.state.state).toBe("asked");
  });
});

describe("the decisions store", () => {
  it("should load who the viewer is, Needs me, the open decisions, the inbox and the runner", async () => {
    const { store } = await loaded();
    const s = store.getState();
    expect(s.status).toBe("ready");
    expect(s.me?.login).toBe("QuantumExplorer");
    expect(s.connection?.state).toBe("connected");
    expect(s.needsMe.map((v) => v.decision.id)[0]).toBe("D-14");
    expect(s.open.every((v) => ["draft", "grading", "needsYou", "deferred"].includes(v.decision.status.state))).toBe(true);
    expect(s.inbox).toHaveLength(3);
    expect(s.runner).toEqual({ enabled: false, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false });
  });

  it("should read a decision again when the backend says it changed, and the inbox on an inbox change", async () => {
    const { api, store } = await loaded();
    await store.getState().load("D-12");
    const read = vi.spyOn(api, "read");
    const inbox = vi.spyOn(api, "inbox");
    api.simulateEdit("D-12");
    await vi.waitFor(() => expect(store.getState().views["D-12"].decision.version).toBe(5));
    expect(read).toHaveBeenCalledWith("D-12");
    await api.dismissDraft("i1", { reason: "Duplicate" });
    await vi.waitFor(() => expect(inbox).toHaveBeenCalled());
    await vi.waitFor(() => expect(store.getState().inbox.map((d) => d.id)).toEqual(["i3", "i2"]));
  });

  it("should say once that a decision changed when an edit loses to someone else's, and show the new version", async () => {
    const { api, store } = await loaded();
    await store.getState().load("D-12");
    api.simulateEdit("D-12", false);
    const error = await store
      .getState()
      .defer("D-12", 4, { kind: "event", name: "the release" })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "version_conflict", currentVersion: 5 });
    expect(store.getState().notices["D-12"]).toBe(CHANGED_NOTICE);
    expect(store.getState().views["D-12"].decision.version).toBe(5);
    // The next edit, against what is shown, goes through and clears the notice.
    await store.getState().defer("D-12", 5, { kind: "event", name: "the release" });
    expect(store.getState().notices["D-12"]).toBeUndefined();
    expect(store.getState().views["D-12"].decision.status.state).toBe("deferred");
  });

  it("should show a dismissed draft gone at once, and bring it back if the backend refuses", async () => {
    const { api, store } = await loaded();
    const draft = store.getState().inbox[0];
    let refuse: (e: unknown) => void = () => undefined;
    api.dismissDraft = () => new Promise((_, reject) => (refuse = reject));
    const pending = store.getState().dismissDraft(draft, "Duplicate");
    expect(store.getState().inbox.map((d) => d.id)).not.toContain(draft.id);
    refuse({ code: "unavailable", message: "The service did not answer." });
    await expect(pending).rejects.toMatchObject({ code: "unavailable" });
    expect(store.getState().inbox.map((d) => d.id)).toContain(draft.id);
  });

  it("should switch the runner at once, and back if the backend refuses", async () => {
    const { api, store } = await loaded();
    api.setRunnerSettings = async () => {
      throw new DecisionsError({ code: "invalid_input", message: "No." });
    };
    const before = store.getState().runner;
    await expect(store.getState().setRunner({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false })).rejects.toMatchObject({ code: "invalid_input" });
    expect(store.getState().runner).toEqual(before);
  });

  it("should keep no device token after signing in", async () => {
    const { store } = await loaded({ state: "signedOut" });
    expect(store.getState().connection?.state).toBe("signedOut");
    await store.getState().signIn("dt_live_SECRET_VALUE");
    expect(store.getState().connection?.state).toBe("connected");
    expect(JSON.stringify(store.getState())).not.toContain("SECRET_VALUE");
  });

  it("should still list decisions only on this Mac while the team's service is out of reach", async () => {
    const { store } = await loaded({ state: "unreachable" });
    expect(store.getState().status).toBe("ready");
    expect(store.getState().connection?.state).toBe("unreachable");
    expect(store.getState().needsMe.map((v) => v.decision.id)).toEqual(["L-3"]);
  });

  it("should say the web page is signed out when the service refuses it", async () => {
    const { store } = await loaded({ mode: "web", state: "signedOut" });
    expect(store.getState().status).toBe("error");
    expect(store.getState().connection?.state).toBe("signedOut");
  });

  it("should load the expectations that need the viewer, and read them again when one changes", async () => {
    const { api, store } = await loaded();
    await vi.waitFor(() => expect(store.getState().needsMeExpectations.map((v) => v.expectation.id)).toEqual(["E-7", "E-5", "E-4"]));
    // The list is read only once a screen asks for it.
    expect(store.getState().expectationList.loaded).toBe(false);
    await store.getState().loadExpectations();
    expect(store.getState().expectationList.items.map((v) => v.expectation.id)).toEqual(["E-7", "E-5", "E-4", "E-3", "E-2", "E-1"]);

    const list = vi.spyOn(api, "expectations");
    const before = store.getState().expectationChanges;
    // The viewer accepts the offered date on another device: it no longer waits on them.
    await api.moveExpectation("E-5", { version: 2, move: "accept" });
    await vi.waitFor(() => expect(store.getState().needsMeExpectations.map((v) => v.expectation.id)).toEqual(["E-7", "E-4"]));
    expect(store.getState().expectationChanges).toBe(before + 1);
    expect(list).toHaveBeenCalledWith(expect.objectContaining({ show: "open" }));
    await vi.waitFor(() =>
      expect(store.getState().expectationList.items.find((v) => v.expectation.id === "E-5")?.expectation.state).toEqual({ state: "agreed" }),
    );
  });

  it("should read one expectation with its sub-expectations, and its trace only when something is wrong", async () => {
    const { api, store } = await loaded();
    const trace = vi.spyOn(api, "traceExpectation");
    await store.getState().loadExpectation("E-1");
    expect(store.getState().expectations["E-1"].standing).toBe("atRisk");
    expect(store.getState().subExpectations["E-1"].map((v) => v.expectation.id)).toEqual(["E-2"]);
    expect(store.getState().traces["E-1"].causes).toEqual(["E-3"]);
    await store.getState().loadExpectation("E-7");
    expect(store.getState().expectations["E-7"].standing).toBe("onTrack");
    expect(store.getState().traces["E-7"]).toBeUndefined();
    expect(trace).toHaveBeenCalledTimes(1);
    await store.getState().loadExpectation("E-99");
    expect(store.getState().expectationMissing["E-99"]).toBe("There is no expectation E-99.");
  });

  it("should say once that an expectation changed when a move loses to someone else's, and show the new version", async () => {
    const { api, store } = await loaded();
    await store.getState().loadExpectation("E-4");
    api.simulateExpectationMove("E-4", false);
    const error = await store
      .getState()
      .moveExpectation("E-4", 1, { move: "agree" })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "version_conflict", currentVersion: 2 });
    expect(store.getState().expectationNotices["E-4"]).toBe(EXPECTATION_CHANGED_NOTICE);
    expect(store.getState().expectations["E-4"].expectation.version).toBe(2);
    // The next move, against what is shown, goes through and clears the notice.
    const moved = await store.getState().moveExpectation("E-4", 2, { move: "agree" });
    expect(moved.expectation.state).toEqual({ state: "agreed" });
    expect(store.getState().expectationNotices["E-4"]).toBeUndefined();
  });

  it("should hold no expectations, and say they need the service, while the team's service is out of reach", async () => {
    const { store } = await loaded({ state: "unreachable" });
    // The decisions on this Mac still load.
    expect(store.getState().status).toBe("ready");
    expect(store.getState().needsMeExpectations).toEqual([]);
    await store.getState().loadExpectations();
    expect(store.getState().expectationList).toMatchObject({ items: [], loaded: true, unavailable: true, error: null });
    await store.getState().loadExpectation("E-1");
    expect(store.getState().expectationMissing["E-1"]).toBe(EXPECTATIONS_NEED_SERVICE);
    expect(needsTheService(new DecisionsError({ code: "unavailable", message: "x" }))).toBe(true);
    expect(needsTheService(new DecisionsError({ code: "unauthorized", message: "x" }))).toBe(true);
    expect(needsTheService(new DecisionsError({ code: "not_found", message: "x" }))).toBe(false);
  });

  it("should load the questions that wait on the viewer, and read them again when one changes", async () => {
    const { api, store } = await loaded();
    await vi.waitFor(() => expect(store.getState().needsMeQuestions.map((v) => v.question.id)).toEqual(["Q-3", "Q-1"]));
    // The list is read only once a screen asks for it.
    expect(store.getState().questionList.loaded).toBe(false);
    await store.getState().loadQuestions();
    expect(store.getState().questionList.items.map((v) => v.question.id)).toEqual(["Q-5", "Q-4", "Q-3", "Q-1"]);
    await store.getState().loadQuestions("closed");
    expect(store.getState().questionList).toMatchObject({ show: "closed", loaded: true });
    expect(store.getState().questionList.items.map((v) => v.question.id)).toEqual(["Q-7", "Q-6", "Q-2"]);
    await store.getState().loadQuestions("open");

    const list = vi.spyOn(api, "questions");
    const before = store.getState().questionChanges;
    // The viewer answers on another device: it no longer waits on them, and it is closed.
    await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 1, text: null });
    await vi.waitFor(() => expect(store.getState().needsMeQuestions.map((v) => v.question.id)).toEqual(["Q-3"]));
    expect(store.getState().questionChanges).toBe(before + 1);
    expect(list).toHaveBeenCalledWith(expect.objectContaining({ show: "open", waitsOn: "QuantumExplorer" }));
    await vi.waitFor(() => expect(store.getState().questionList.items.map((v) => v.question.id)).toEqual(["Q-5", "Q-4", "Q-3"]));
    // Someone else's answer to a question the viewer asked arrives the same way.
    await store.getState().loadQuestion("Q-5");
    await api.moveQuestionAs("lklimek", "Q-5", { move: "answer", choice: 2, text: null });
    await vi.waitFor(() => expect(store.getState().questionList.items.map((v) => v.question.id)).toEqual(["Q-4", "Q-3"]));
    expect(store.getState().questionChanges).toBe(before + 2);
  });

  it("should read one question, ask one, and move one at the version that was shown", async () => {
    const { api, store } = await loaded();
    await store.getState().loadQuestion("Q-1");
    expect(store.getState().questions["Q-1"]).toMatchObject({ needsMe: true, moves: ["answer", "askBack"] });
    await store.getState().loadQuestion("Q-99");
    expect(store.getState().questionMissing["Q-99"]).toBe("There is no question Q-99.");

    const send = vi.spyOn(api, "moveQuestion");
    const moved = await store.getState().moveQuestion("Q-1", 1, { move: "answer", choice: 0, text: "For voting keys only." });
    expect(send).toHaveBeenCalledWith("Q-1", { version: 1, move: "answer", choice: 0, text: "For voting keys only." });
    expect(moved.question.state).toMatchObject({ state: "answered", answer: { choice: 0, text: "For voting keys only." } });
    expect(store.getState().questions["Q-1"].question.version).toBe(2);
    await vi.waitFor(() => expect(store.getState().needsMeQuestions.map((v) => v.question.id)).toEqual(["Q-3"]));

    const asked = await store.getState().fileQuestion("ui-key-store-0001", {
      question: "Is the testnet reset on the 12th?",
      context: "",
      askedOf: { kind: "person", login: "shumkov" },
      choices: [],
      project: null,
      blocks: [],
      threads: [],
    });
    expect(asked.question.id).toBe("Q-8");
    expect(store.getState().questions["Q-8"]).toMatchObject({ waitsOn: "shumkov", needsMe: false });
  });

  it("should say once that a question changed when a move loses to someone else's, and show the new version", async () => {
    const { api, store } = await loaded();
    await store.getState().loadQuestion("Q-1");
    api.simulateQuestionMove("Q-1", false);
    const error = await store
      .getState()
      .moveQuestion("Q-1", 1, { move: "answer", choice: 0, text: null })
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "version_conflict", currentVersion: 2 });
    expect(store.getState().questionNotices["Q-1"]).toBe(QUESTION_CHANGED_NOTICE);
    expect(store.getState().questions["Q-1"].question.version).toBe(2);
    // The next move, against what is shown, goes through and clears the notice.
    await store.getState().moveQuestion("Q-1", 2, { move: "answer", choice: 0, text: null });
    expect(store.getState().questionNotices["Q-1"]).toBeUndefined();
    store.getState().dismissQuestionNotice("Q-1");
  });

  it("should hold no questions, and say they need the service, while the team's service is out of reach", async () => {
    const { store } = await loaded({ state: "unreachable" });
    expect(store.getState().status).toBe("ready");
    expect(store.getState().needsMeQuestions).toEqual([]);
    await store.getState().loadQuestions();
    expect(store.getState().questionList).toMatchObject({ items: [], loaded: true, unavailable: true, error: null });
    await store.getState().loadQuestion("Q-1");
    expect(store.getState().questionMissing["Q-1"]).toBe(QUESTIONS_NEED_SERVICE);
    expect(QUESTIONS_NEED_SERVICE).toBe("Questions need the team's decisions service, which is not connected.");
  });

  it("should read the roadmap, open or closed, and one epic with the rows of what is in its way", async () => {
    const { store } = await loaded();
    expect(store.getState().roadmap).toMatchObject({ view: null, loaded: false });
    await store.getState().loadRoadmap();
    const open = store.getState().roadmap;
    expect(open).toMatchObject({ show: "open", loaded: true, unavailable: false, error: null });
    expect(open.view?.categories.map((c) => c.category.title)).toEqual(["Core platform", "PQAI", "Wallets"]);
    await store.getState().loadRoadmap("closed");
    expect(store.getState().roadmap.view?.categories[2].epics.map((v) => v.epic.id)).toEqual(["R-4"]);
    // Asked again without saying which, it keeps the half that is shown.
    await store.getState().loadRoadmap();
    expect(store.getState().roadmap.show).toBe("closed");

    await store.getState().loadEpic("R-1");
    const s = store.getState();
    expect(s.epics["R-1"].inTheWay).toEqual({ decisions: ["D-12", "D-15"], questions: ["Q-5"], expectations: ["E-1"] });
    // What is in its way is held, so the page can show each as its row.
    expect(s.open.some((v) => v.decision.id === "D-12") || s.views["D-12"]).toBeTruthy();
    expect(s.questions["Q-5"].question.id).toBe("Q-5");
    expect(s.expectations["E-1"].standing).toBe("atRisk");
    await store.getState().loadEpic("R-99");
    expect(store.getState().epicMissing["R-99"]).toBe("There is no epic R-99.");
  });

  it("should count a change of the roadmap, and every change of what can be in an epic's way", async () => {
    const { api, store } = await loaded();
    const changes = () => store.getState().roadmapChanges;
    const start = changes();
    await api.putCategory("tools", { title: "Tools" });
    expect(changes()).toBe(start + 1);
    await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
    expect(changes()).toBe(start + 2);
    api.simulateExpectationMove("E-4");
    await vi.waitFor(() => expect(changes()).toBe(start + 3));
    api.simulateEdit("D-12");
    expect(changes()).toBe(start + 4);
    // An inbox draft is in no epic's way.
    await api.dismissDraft("i1", { reason: "Duplicate" });
    expect(changes()).toBe(start + 4);
  });

  it("should make, change, join and take out at the version that was shown, and show each answer at once", async () => {
    const { store } = await loaded();
    await store.getState().loadRoadmap();
    const made = await store.getState().createEpic("ui-epic-0001", { title: "Voting keys", category: "pqai" });
    expect(made.epic).toMatchObject({ id: "R-9", madeBy: { kind: "person", login: "QuantumExplorer" } });
    expect(store.getState().epics["R-9"]).toEqual(made);
    // The list a screen has read is read again: the new epic is in its category.
    await vi.waitFor(() => expect(store.getState().roadmap.view?.categories[1].epics.map((v) => v.epic.id)).toContain("R-9"));
    const issue = { kind: "issue", repo: "dashpay/platform", number: 7300 } as const;
    const joined = await store.getState().joinEpic("R-9", 1, issue);
    expect(joined).toMatchObject({ movedFrom: null, skipped: null, epic: { counts: { issues: 1 } } });
    // Shown in the list in place, without waiting for a reload.
    expect(store.getState().roadmap.view?.categories[1].epics.find((v) => v.epic.id === "R-9")?.counts.issues).toBe(1);
    const left = await store.getState().leaveEpic("R-9", 2, issue);
    expect(left.epic.leftOut).toEqual([issue]);
    const done = await store.getState().updateEpic("R-9", 3, [{ field: "state", value: "done" }]);
    expect(done.epic.state.state).toBe("done");
    // Done, it leaves the open half of the roadmap.
    await vi.waitFor(() => expect(store.getState().roadmap.view?.categories[1].epics.map((v) => v.epic.id)).not.toContain("R-9"));
    await store.getState().putCategory(" tools ", { title: "Tools" });
    await vi.waitFor(() => expect(store.getState().roadmap.view?.categories.map((c) => c.category.name)).toContain("tools"));
    await store.getState().removeCategory("tools");
    await vi.waitFor(() => expect(store.getState().roadmap.view?.categories.map((c) => c.category.name)).not.toContain("tools"));
  });

  it("should say once that an epic changed when a change loses to someone else's, and show the new version", async () => {
    const { api, store } = await loaded();
    await store.getState().loadEpic("R-5");
    (await api.roadmapMock()).simulateEpicEdit("R-5", false);
    const version = store.getState().epics["R-5"].epic.version;
    const error = await store
      .getState()
      .updateEpic("R-5", version, [{ field: "title", value: "Segregated witness" }])
      .catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DecisionsError);
    expect(error).toMatchObject({ code: "version_conflict", currentVersion: version + 1 });
    expect(store.getState().epicNotices["R-5"]).toBe(EPIC_CHANGED_NOTICE);
    expect(store.getState().epics["R-5"].epic.version).toBe(version + 1);
    // The next change, against what is shown, goes through and clears the notice.
    await store.getState().updateEpic("R-5", version + 1, [{ field: "title", value: "Segregated witness" }]);
    expect(store.getState().epicNotices["R-5"]).toBeUndefined();
    store.getState().dismissEpicNotice("R-5");
    // A refusal that is no conflict leaves no notice: the form shows it.
    const refused = await store
      .getState()
      .joinEpic("R-5", version + 2, { kind: "issue", repo: "dashpay/platform", number: 7101 })
      .catch((e: unknown) => e);
    expect(refused).toMatchObject({ code: "invalid_transition", problems: [{ field: "move" }] });
    expect(store.getState().epicNotices["R-5"]).toBeUndefined();
  });

  it("should hold no roadmap, and say it needs the service, while the team's service is out of reach", async () => {
    for (const state of ["unreachable", "signedOut"] as const) {
      const { store } = await loaded({ state });
      await store.getState().loadRoadmap();
      expect(store.getState().roadmap).toMatchObject({ view: null, loaded: true, unavailable: true, error: null });
      await store.getState().loadEpic("R-1");
      expect(store.getState().epicMissing["R-1"]).toBe(ROADMAP_NEEDS_SERVICE);
    }
    expect(ROADMAP_NEEDS_SERVICE).toBe("The roadmap needs the team's decisions service, which is not connected.");
  });

  it("should count the drafts that wait for the viewer, and read the meetings again when one changes", async () => {
    const { api, store } = await loaded();
    await vi.waitFor(() => expect(store.getState().meetingDrafts).toBe(5));
    await store.getState().loadMeetings();
    expect(store.getState().meetingList.items.map((v) => v.meeting.id)).toEqual(["M-4", "M-3"]);
    await store.getState().loadMeeting("M-4");
    const changes = store.getState().meetingChanges;
    // Discarded in another window: the change event reads the count and the list again.
    await api.discardMeetingDraft("M-3", "d3", { expectedVersion: 3 });
    await vi.waitFor(() => expect(store.getState().meetingDrafts).toBe(4));
    await vi.waitFor(() => expect(store.getState().meetingList.items.map((v) => v.meeting.id)).toEqual(["M-4"]));
    expect(store.getState().meetingChanges).toBe(changes + 1);
  });

  it("should confirm a draft at the version that was shown, and list the record it became where its kind is listed", async () => {
    const { store } = await loaded();
    await store.getState().loadMeeting("M-4");
    const result = await store.getState().confirmMeetingDraft("M-4", "d2", 1, null);
    expect(result.record.kind).toBe("question");
    expect(store.getState().meetings["M-4"].meeting.version).toBe(2);
    expect(store.getState().meetings["M-4"].newDrafts).toBe(3);
    await vi.waitFor(() => expect(store.getState().meetingDrafts).toBe(4));
    const discarded = await store.getState().discardMeetingDraft("M-4", "d1", 2);
    expect(discarded.meeting.drafts[0].state.state).toBe("discarded");
  });

  it("should say once that a meeting changed when a change loses to someone else's, and show the new version", async () => {
    const { api, store } = await loaded();
    await store.getState().loadMeeting("M-4");
    (await api.meetingsMock()).simulateMeetingChange("M-4", false);
    await expect(store.getState().discardMeetingDraft("M-4", "d1", 1)).rejects.toMatchObject({ code: "version_conflict", currentVersion: 2 });
    expect(store.getState().meetingNotices["M-4"]).toBe(MEETING_CHANGED_NOTICE);
    expect(store.getState().meetings["M-4"].meeting.version).toBe(2);
    await store.getState().discardMeetingDraft("M-4", "d1", 2);
    expect(store.getState().meetingNotices["M-4"]).toBeUndefined();
  });

  it("should hold no meetings, and say they need the service, while the team's service is out of reach", async () => {
    const { store } = await loaded({ state: "unreachable" });
    await store.getState().loadMeetings();
    expect(store.getState().meetingList).toMatchObject({ loaded: true, unavailable: true, items: [] });
    await store.getState().loadMeeting("M-4");
    expect(store.getState().meetingMissing["M-4"]).toBe(MEETINGS_NEED_SERVICE);
    expect(store.getState().meetingDrafts).toBe(0);
    expect(MEETINGS_NEED_SERVICE).toBe("Meetings need the team's decisions service.");
  });

  it("should read the meetings on this computer and Google Meet, and keep what each answers", async () => {
    const { store } = await loaded();
    await store.getState().loadMeetingQueue();
    expect(store.getState().meetingQueue.entries.map((e) => e.state)).toEqual(["drafting", "waiting", "failed", "waiting"]);
    await store.getState().forgetMeeting("mq_9b4c");
    await vi.waitFor(() => expect(store.getState().meetingQueue.entries).toHaveLength(3));
    await store.getState().loadGoogle();
    expect(store.getState().google?.state).toBe("signedOut");
    await store.getState().googleSignIn();
    expect(store.getState().google?.state).toBe("signedIn");
  });

  it("should be inert where no provider wires the area in", () => {
    function Probe() {
      return createElement("span", null, useDecisions((s) => (s.enabled ? "on" : "off")));
    }
    render(createElement(Probe));
    expect(screen.getByText("off")).toBeInTheDocument();
  });
});

describe("dayBound", () => {
  it("should turn a day into the start of it, or the end of it, in local time", () => {
    expect(dayBound("2026-12-16", false)).toBe(new Date(2026, 11, 16).toISOString());
    expect(dayBound("2026-12-16", true)).toBe(new Date(2026, 11, 17).toISOString());
    expect(dayBound("", false)).toBeNull();
    expect(dayBound("16/12/2026", false)).toBeNull();
  });
});

describe("a decision that is no longer there for the viewer", () => {
  it("should let go of what was read before, so that no screen goes on showing it", async () => {
    const { api, store } = await loaded();
    const id = store.getState().open.find((v) => v.decision.id.startsWith("D-"))!.decision.id;
    await store.getState().load(id);
    expect(store.getState().views[id]).toBeDefined();
    // Its decider made it restricted, and the viewer is not one of its readers.
    vi.spyOn(api, "read").mockRejectedValue(new DecisionsError({ code: "not_found", message: `There is no decision ${id}.` }));
    await store.getState().load(id);
    const after = store.getState();
    expect(after.views[id]).toBeUndefined();
    expect(after.history[id]).toBeUndefined();
    expect(after.open.map((v) => v.decision.id)).not.toContain(id);
    expect(after.needsMe.map((v) => v.decision.id)).not.toContain(id);
    expect(after.missing[id]).toBe(`There is no decision ${id}.`);
  });
});
