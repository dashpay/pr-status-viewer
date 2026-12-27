// Questions in the mock backend: the made-up data, and the calls of the
// contract over it, with core's refusals.
import { describe, expect, it } from "vitest";
import { createMockDecisionsApi } from "./mockApi";
import { MOCK_VIEWER } from "./data";
import { MOCK_ANSWERER, MOCK_ASKER, MOCK_DEVICE, MOCK_OTHER, MOCK_T3_REPOS } from "./questions";
import type { DecisionsChange, NewQuestion, PrepareQuestionRequest, QuestionView } from "../types";

const NOW = Date.UTC(2026, 11, 17, 12);

const mock = (options: Parameters<typeof createMockDecisionsApi>[0] = {}) => createMockDecisionsApi({ latencyMs: 0, now: NOW, ...options });

async function everything(api = mock()): Promise<Record<string, QuestionView>> {
  const { items } = await api.questions({ show: "all", limit: 200 });
  return Object.fromEntries(items.map((v) => [v.question.id, v]));
}

const asking = (extra: Partial<NewQuestion> = {}): NewQuestion => ({
  question: "Is the testnet reset on the 12th?",
  context: "",
  askedOf: { kind: "person", login: MOCK_ASKER },
  choices: [],
  project: null,
  blocks: [],
  threads: [],
  ...extra,
});

const toPrepare = (extra: Partial<PrepareQuestionRequest> = {}): PrepareQuestionRequest => ({
  question: "Are we using ML-DSA-44 for voting keys?",
  context: "",
  askedOf: MOCK_ASKER,
  project: "dashpay/platform",
  blocks: [],
  ...extra,
});

const refusal = (pending: Promise<unknown>) => pending.then(() => expect.unreachable("it was not refused"), (e: unknown) => e);

describe("the made-up questions", () => {
  it("should hold one that waits on the viewer with Yes and No to pick from", async () => {
    const all = await everything();
    expect(all["Q-1"].question).toMatchObject({
      question: "Are we using ML-DSA-44 for voting keys?",
      askedBy: MOCK_ASKER,
      askedOf: { kind: "person", login: MOCK_VIEWER },
      choices: ["Yes", "No"],
      state: { state: "asked" },
    });
    expect(all["Q-1"]).toMatchObject({ waitsOn: MOCK_VIEWER, needsMe: true, responseOverdue: true, moves: ["answer", "askBack"] });
  });

  it("should hold one the viewer asked that is answered, whose thread was told", async () => {
    const all = await everything();
    const q = all["Q-2"].question;
    expect(q).toMatchObject({ askedBy: MOCK_VIEWER, askedOf: { kind: "person", login: MOCK_ANSWERER }, answers: 1, threads: ["thr_fetch_rename"] });
    expect(q.state).toMatchObject({ state: "answered", answer: { choice: null, by: MOCK_ANSWERER } });
    expect(q.told).toMatchObject({ answer: 1, by: MOCK_DEVICE, before: null });
    expect(all["Q-2"]).toMatchObject({ waitsOn: null, needsMe: false, moves: [] });
  });

  it("should hold one that was asked back, one between other people, one for a team, one the viewer answered and one withdrawn", async () => {
    const all = await everything();
    expect(all["Q-3"].question).toMatchObject({ askedBy: MOCK_VIEWER, state: { state: "clarifying" } });
    expect(all["Q-3"]).toMatchObject({ waitsOn: MOCK_VIEWER, needsMe: true, moves: ["clarify", "addContext", "withdraw"] });
    expect(all["Q-4"].question).toMatchObject({ askedBy: MOCK_ASKER, askedOf: { kind: "person", login: MOCK_ANSWERER } });
    expect(all["Q-4"]).toMatchObject({ needsMe: false, moves: [] });
    // A question for a team went to the team's lead.
    expect(all["Q-5"].question.askedOf).toEqual({ kind: "team", team: "mobile", answers: MOCK_ASKER });
    expect(all["Q-5"].question.choices).toEqual(["Yes", "No", "Not decided yet"]);
    expect(all["Q-5"]).toMatchObject({ waitsOn: MOCK_ASKER, moves: ["addContext", "withdraw"] });
    // The viewer can still change an answer they gave.
    expect(all["Q-6"].question.state).toMatchObject({ state: "answered", answer: { choice: 0, text: "They hold most of the stake.", by: MOCK_VIEWER } });
    expect(all["Q-6"].moves).toEqual(["answer"]);
    expect(all["Q-7"].question.state).toEqual({ state: "withdrawn" });
    expect(Object.keys(all)).toHaveLength(7);
    // Everyone they are between may sign in.
    const people = (await mock().people()).map((p) => p.login);
    for (const who of [MOCK_ASKER, MOCK_ANSWERER, MOCK_OTHER, MOCK_VIEWER]) expect(people).toContain(who);
  });
});

describe("listing", () => {
  it("should list the open ones by default, newest first, and filter by who is involved and whom it waits on", async () => {
    const api = mock();
    const ids = async (query: Parameters<typeof api.questions>[0]) => (await api.questions(query)).items.map((v) => v.question.id);
    expect(await ids({})).toEqual(["Q-5", "Q-4", "Q-3", "Q-1"]);
    expect(await ids({ show: "closed" })).toEqual(["Q-7", "Q-6", "Q-2"]);
    expect(await ids({ show: "all" })).toEqual(["Q-7", "Q-6", "Q-5", "Q-4", "Q-3", "Q-2", "Q-1"]);
    expect(await ids({ waitsOn: MOCK_VIEWER.toLowerCase() })).toEqual(["Q-3", "Q-1"]);
    expect(await ids({ involves: MOCK_OTHER })).toEqual(["Q-3"]);
    expect(await ids({ involves: MOCK_ANSWERER, show: "all" })).toEqual(["Q-6", "Q-4", "Q-2"]);
  });

  it("should list only the questions whose threads are still to be told, when asked", async () => {
    const api = mock();
    const ids = async (query: Parameters<typeof api.questions>[0]) => (await api.questions(query)).items.map((v) => v.question.id);
    // Q-2 is answered and names a thread, but a computer took its answer: told.
    expect(await ids({ show: "all", needsTelling: true })).toEqual([]);
    expect(await ids({ show: "closed", needsTelling: false })).toEqual(["Q-7", "Q-6", "Q-2"]);
    // Q-5 names a thread and waits for its answer. Once it has one, it is to be told.
    expect((await api.question("Q-5")).question.threads).toEqual(["thr_ios_build"]);
    const lead = (await api.question("Q-5")).waitsOn!;
    await api.moveQuestionAs(lead, "Q-5", { move: "answer", choice: 0, text: null });
    expect(await ids({ show: "all", needsTelling: true })).toEqual(["Q-5"]);
    expect(await ids({ show: "closed", needsTelling: true, involves: MOCK_VIEWER })).toEqual(["Q-5"]);
    // An open question is never to be told, and a filter left out lists as before.
    expect(await ids({ needsTelling: true })).toEqual([]);
    expect(await ids({ show: "closed" })).toContain("Q-5");
  });

  it("should page with a cursor", async () => {
    const api = mock();
    const first = await api.questions({ show: "all", limit: 3 });
    expect(first.items.map((v) => v.question.id)).toEqual(["Q-7", "Q-6", "Q-5"]);
    const second = await api.questions({ show: "all", limit: 3, cursor: first.nextCursor });
    const third = await api.questions({ show: "all", limit: 3, cursor: second.nextCursor });
    expect(third.items.map((v) => v.question.id)).toEqual(["Q-1"]);
    expect(third.nextCursor).toBeNull();
  });

  it("should read one, and say so when there is none", async () => {
    const api = mock();
    expect((await api.question("Q-1")).question.id).toBe("Q-1");
    expect(await refusal(api.question("Q-99"))).toMatchObject({ code: "not_found", message: "There is no question Q-99." });
  });
});

describe("asking", () => {
  it("should ask one, announce it, and ask it once for a key sent twice", async () => {
    const api = mock();
    const seen: DecisionsChange[] = [];
    await api.onChange((c) => seen.push(c));
    const asked = await api.fileQuestion({ key: "ui-key-q-0001", question: asking({ choices: [" Yes ", "No"], threads: ["thr_1"] }) });
    expect(asked.alreadyExisted).toBe(false);
    expect(asked.question.question).toMatchObject({ id: "Q-8", askedBy: MOCK_VIEWER, choices: ["Yes", "No"], threads: ["thr_1"], version: 1 });
    expect(asked.question).toMatchObject({ waitsOn: MOCK_ASKER, needsMe: false, moves: ["addContext", "withdraw"] });
    expect(seen).toEqual([{ subject: "question", seq: expect.any(Number), at: expect.any(String), question: "Q-8", version: 1 }]);
    const again = await api.fileQuestion({ key: "ui-key-q-0001", question: asking({ question: "Another one?" }) });
    expect(again.alreadyExisted).toBe(true);
    expect(again.question.question.question).toBe("Is the testnet reset on the 12th?");
    expect(seen).toHaveLength(1);
  });

  it("should address a question for a team to its lead as Settings has the team now", async () => {
    const api = mock();
    await api.putTeam("mobile", { title: "Mobile", lead: MOCK_ANSWERER, members: [] });
    const asked = await api.fileQuestion({ key: "ui-key-q-0002", question: asking({ askedOf: { kind: "team", team: "mobile" } }) });
    expect(asked.question.question.askedOf).toEqual({ kind: "team", team: "mobile", answers: MOCK_ANSWERER });
    expect(await refusal(api.fileQuestion({ key: "ui-key-q-0003", question: asking({ askedOf: { kind: "team", team: "core" } }) }))).toMatchObject({
      code: "invalid_input",
      problems: [{ field: "askedOf", message: "There is no team named core." }],
    });
  });

  it("should refuse what core refuses, someone who cannot sign in, and a decision the register does not hold", async () => {
    const api = mock();
    const bad = await refusal(
      api.fileQuestion({
        key: "ui-key-q-0004",
        question: asking({
          question: "Reset the testnet",
          askedOf: { kind: "person", login: "stranger" },
          blocks: [
            { kind: "decision", decision: "D-999" },
            { kind: "decision", decision: "L-3" },
          ],
        }),
      }),
    );
    expect(bad).toMatchObject({ code: "invalid_input" });
    expect((bad as { problems: { field: string; message: string }[] }).problems).toEqual([
      { field: "question", message: "The question must end in a question mark." },
      { field: "askedOf", message: "stranger is not on the list of people who may sign in, so could never answer." },
      { field: "blocks[0]", message: "There is no decision D-999." },
      { field: "blocks[1]", message: "L-3 is a local decision, kept on one computer. Only a decision in the team's register can be named here." },
    ]);
    expect(await refusal(api.fileQuestion({ key: "ui-key-q-0005", question: asking({ askedOf: { kind: "person", login: MOCK_VIEWER } }) }))).toMatchObject({
      problems: [{ field: "askedOf", message: "A question is for someone else. Name another person or a team." }],
    });
    // Nothing was stored.
    expect(Object.keys(await everything(api))).toHaveLength(7);
  });
});

describe("moving", () => {
  it("should answer with a choice, announce it, and take it off what waits on the viewer", async () => {
    const api = mock();
    const seen: DecisionsChange[] = [];
    await api.onChange((c) => seen.push(c));
    const answered = await api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null });
    expect(answered.question.state).toMatchObject({ state: "answered", answer: { choice: 0, text: null, by: MOCK_VIEWER } });
    expect(answered).toMatchObject({ waitsOn: null, needsMe: false, moves: ["answer"] });
    expect(seen).toEqual([expect.objectContaining({ subject: "question", question: "Q-1", version: 2 })]);
    expect((await api.questions({ waitsOn: MOCK_VIEWER })).items.map((v) => v.question.id)).toEqual(["Q-3"]);
    // It is among the closed ones now.
    expect((await api.questions({ show: "closed" })).items.map((v) => v.question.id)).toContain("Q-1");
  });

  it("should refuse the other side's move, an old version and an empty answer, as core does", async () => {
    const api = mock();
    // Q-5 was asked by the viewer: answering it is the other side's.
    expect(await refusal(api.moveQuestion("Q-5", { version: 1, move: "answer", choice: 0, text: null }))).toMatchObject({
      code: "not_allowed",
      message: `Only ${MOCK_ASKER}, who was asked, can do this.`,
    });
    expect(await refusal(api.moveQuestion("Q-1", { version: 9, move: "answer", choice: 0, text: null }))).toMatchObject({
      code: "version_conflict",
      currentVersion: 1,
    });
    expect(await refusal(api.moveQuestion("Q-1", { version: 1, move: "answer", choice: null, text: null }))).toMatchObject({
      code: "invalid_input",
      problems: [{ field: "text", message: "Pick one of the answers, or answer in your own words." }],
    });
    expect(await refusal(api.moveQuestion("Q-7", { version: 2, move: "withdraw", reason: null }))).toMatchObject({ code: "invalid_transition" });
  });

  it("should let the other side move, as the service would record it", async () => {
    const api = mock();
    const answered = await api.moveQuestionAs(MOCK_ASKER, "Q-5", { move: "answer", choice: 2, text: null });
    expect(answered.question.state).toMatchObject({ state: "answered", answer: { choice: 2, by: MOCK_ASKER } });
    api.simulateQuestionMove("Q-1", false);
    expect((await api.question("Q-1")).question.version).toBe(2);
  });
});

describe("having an agent prepare a question as a decision", () => {
  const on = async () => {
    const api = mock();
    await api.setRunnerSettings({ enabled: true, maxStartsPerDay: 2, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    return api;
  };

  it("should start a thread and ask no question, only while this computer carries out decisions", async () => {
    const off = mock();
    expect(await refusal(off.prepareQuestion(toPrepare()))).toMatchObject({
      code: "not_allowed",
      message: 'Turn on "This computer carries out decisions" in the Decisions settings to have an agent prepare a question as a decision.',
    });
    const api = await on();
    expect(await api.prepareQuestion(toPrepare())).toEqual({ thread: "thr_prepare_1" });
    expect(Object.keys(await everything(api))).toHaveLength(7);
  });

  it("should refuse a question core refuses and a repository with no T3 Code project here", async () => {
    const api = await on();
    expect(MOCK_T3_REPOS).toEqual(["dashpay/platform"]);
    const bad = await refusal(api.prepareQuestion(toPrepare({ question: "Use ML-DSA-44", project: "dashpay/grovedb" })));
    expect(bad).toMatchObject({ code: "invalid_input" });
    expect((bad as { problems: { field: string }[] }).problems.map((p) => p.field)).toEqual(["question", "project"]);
    expect(await refusal(api.prepareQuestion(toPrepare({ askedOf: MOCK_VIEWER })))).toMatchObject({
      problems: [{ field: "askedOf", message: "A question is for someone else. Name another person or a team." }],
    });
  });

  it("should count each start against the day's started threads", async () => {
    const api = await on();
    await api.prepareQuestion(toPrepare());
    await api.prepareQuestion(toPrepare());
    expect(await refusal(api.prepareQuestion(toPrepare()))).toMatchObject({ code: "rate_limited", message: "Today's limit of 2 started threads is reached." });
  });

  it("should not be there on the web page", async () => {
    const web = mock({ mode: "web" });
    expect(web.features).toMatchObject({ questions: true, prepareQuestion: false });
    expect(await refusal(web.prepareQuestion(toPrepare()))).toMatchObject({ code: "not_allowed" });
  });
});

describe("without the team's service", () => {
  it("should answer no question call while the service is away or the app is signed out", async () => {
    for (const [state, code] of [
      ["unreachable", "unavailable"],
      ["signedOut", "unauthorized"],
    ] as const) {
      const api = mock({ state });
      expect(await refusal(api.questions({}))).toMatchObject({ code });
      expect(await refusal(api.question("Q-1"))).toMatchObject({ code });
      expect(await refusal(api.fileQuestion({ key: "ui-key-q-0009", question: asking() }))).toMatchObject({ code });
      expect(await refusal(api.moveQuestion("Q-1", { version: 1, move: "answer", choice: 0, text: null }))).toMatchObject({ code });
    }
  });

  it("should start with none where the register is empty", async () => {
    expect((await mock({ state: "empty" }).questions({ show: "all" })).items).toEqual([]);
  });
});
