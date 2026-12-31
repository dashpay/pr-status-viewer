// The mock backend's port of core's `together.rs`: deciding with colleagues.
// Only the mock uses it; the UI shows the backend's `TogetherView` as sent.
// Change it together with core. A refusal is thrown as `Refusal`, which the
// mock turns into the contract's error.

import type {
  Answer,
  Choice,
  Decision,
  ErrorCode,
  Login,
  OptionId,
  Person,
  StaleReason,
  Together,
  TogetherState,
  TogetherStep,
  TogetherView,
} from "../types";

/** Core's `OVERRIDE_NEEDS` and `OVERRIDE_NEEDS_FOR_CTO`. */
export const OVERRIDE_NEEDS = 1;
export const OVERRIDE_NEEDS_FOR_CTO = 3;

export class Refusal extends Error {
  constructor(
    readonly code: ErrorCode,
    message: string,
    readonly field: string | null = null,
  ) {
    super(message);
  }
}

const same = (a: Login, b: Login) => a.toLowerCase() === b.toLowerCase();
const sameAnswer = (a: Answer, b: Answer) =>
  a.kind === "option" ? b.kind === "option" && a.option === b.option : b.kind === "other" && a.text === b.text;
const has = (list: Login[], who: Login) => list.some((one) => same(one, who));

/** Core's `names`. */
export function names(who: Login[]): string {
  if (who.length === 0) return "nobody";
  if (who.length === 1) return who[0];
  return `${who.slice(0, -1).join(", ")} and ${who[who.length - 1]}`;
}

export function parties(d: Decision): Login[] {
  return [d.decider, ...(d.together?.colleagues.map((c) => c.login) ?? [])];
}

const choiceOf = (t: Together, who: Login): Choice | undefined => t.choices.find((c) => same(c.by, who));

export function stillToChoose(d: Decision): Login[] {
  const t = d.together;
  return t ? parties(d).filter((p) => !choiceOf(t, p)) : [];
}

function overruledBy(d: Decision, option: OptionId): Login[] {
  const t = d.together;
  if (!t) return [];
  return parties(d).filter((p) => {
    const choice = choiceOf(t, p);
    return !choice || !sameAnswer(choice.answer, { kind: "option", option });
  });
}

/** Core's `check_grading_for`: null when the grading supports it, else why not. `stale` is the view's own list. */
function gradingProblem(d: Decision, option: OptionId, stale: StaleReason[]): string | null {
  const g = d.grading;
  if (!g) return "An override needs a grading that picks the option, and there is none. Ask for one.";
  const changed = d.together?.textChangedAt;
  if (stale.length > 0 || (changed && Date.parse(changed) >= Date.parse(g.askedAt ?? g.gradedAt))) {
    return "The grading may be out of date, so it cannot support an override. Ask for another.";
  }
  const picked = g.report.pick.option;
  return picked === option ? null : `The grader picked option ${picked}, not ${option}, so an override cannot make ${option} final.`;
}

/** Core's `together_state`. */
export function togetherState(d: Decision, stale: StaleReason[]): TogetherState | null {
  const t = d.together;
  if (!t || d.status.state !== "needsYou") return null;
  const first = t.choices[0]?.answer;
  if (!first || t.choices.every((c) => sameAnswer(c.answer, first))) return stillToChoose(d).length === 0 ? "agreed" : "waiting";
  const asked = t.overrideAsked;
  if (!asked || gradingProblem(d, asked.option, stale)) return "deadlock";
  const agreed = asked.answers.filter((a) => a.agrees).length;
  if (agreed >= asked.needs) return "overrideAgreed";
  return agreed + (asked.asked.length - asked.answers.length) < asked.needs ? "deadlock" : "overrideAsked";
}

/** Core's `check_override`: null when it can be asked for, else why not. */
function overrideProblem(d: Decision, option: OptionId, stale: StaleReason[]): string | null {
  const t = d.together;
  if (!t) return "No colleague is involved in this decision, so its decider answers it alone.";
  const state = togetherState(d, stale);
  if (state === "waiting") return `It still waits for the choice of ${names(stillToChoose(d))}.`;
  if (state === "agreed") return "There is no deadlock, so there is nothing to override.";
  if (!t.choices.some((c) => sameAnswer(c.answer, { kind: "option", option }))) {
    return `Nobody chose option ${option}, so it cannot win a deadlock.`;
  }
  const words = t.choices.find((c) => {
    const answer = c.answer;
    return answer.kind === "other" && !d.options.some((o) => o.whatItMeans.trim() === answer.text.trim());
  });
  if (words) {
    return `${words.by} answered in their own words, which the grader has not weighed. Add those words as an option and ask for another grading.`;
  }
  return gradingProblem(d, option, stale);
}

function finalAnswer(d: Decision, state: TogetherState | null): Answer | null {
  if (state === "agreed") return d.together?.choices[0]?.answer ?? null;
  const asked = d.together?.overrideAsked;
  return state === "overrideAgreed" && asked ? { kind: "option", option: asked.option } : null;
}

/** Core's `TogetherView::of`. */
export function togetherView(d: Decision, stale: StaleReason[]): TogetherView | null {
  const state = togetherState(d, stale);
  if (!state) return null;
  let canOverride: OptionId | null = null;
  let overrideBlocked: string | null = null;
  if (state === "deadlock") {
    const picked = d.grading?.report.pick.option;
    overrideBlocked = picked ? overrideProblem(d, picked, stale) : gradingProblem(d, "", stale);
    if (!overrideBlocked && picked) canOverride = picked;
  }
  return { state, waitingFor: stillToChoose(d), finalAnswer: finalAnswer(d, state), canOverride, overrideBlocked };
}

/** Core's `Decision::waits_on`. */
export function waitsOn(d: Decision): Login[] {
  if (d.status.state !== "needsYou") return [];
  const state = togetherState(d, []);
  const asked = d.together?.overrideAsked;
  if (state === "waiting") return stillToChoose(d);
  if (state === "overrideAsked" && asked) return asked.asked.filter((who) => !asked.answers.some((a) => same(a.by, who)));
  return parties(d);
}

/** Core's `settle_together`: what an edit from `before` to `after` does to the choices kept. */
export function settle(before: Decision, after: Decision, now: string): Decision {
  const held = before.together;
  let t = after.together;
  if (!held || !t) return after;
  const json = JSON.stringify;
  const reworded = before.options.some((old) => json(after.options.find((o) => o.id === old.id)) !== json(old));
  if (after.question !== before.question || after.whyItMatters !== before.whyItMatters || reworded) t = { ...t, textChangedAt: now };
  const old = held.overrideAsked;
  const asked = t.overrideAsked;
  if (old && asked && old.at === asked.at && same(old.by, asked.by)) {
    const answers = (of: Together) => json(of.choices.map((c) => [c.by, c.answer]));
    if (
      after.grading?.report.pick.option !== asked.option ||
      answers(held) !== answers(t) ||
      json(held.colleagues) !== json(t.colleagues) ||
      json(before.options) !== json(after.options) ||
      after.question !== before.question ||
      after.visibility !== before.visibility
    ) {
      t = { ...t, overrideAsked: null };
    }
  }
  return { ...after, together: t };
}

/** Core's `decide_together`, for everything but the final decision, which `finalOf` gives. */
export function applyStep(d: Decision, step: TogetherStep, who: Login, people: Person[], stale: StaleReason[], now: string): Decision {
  if (d.id.startsWith("L-")) {
    throw new Refusal("invalid_transition", "A local decision is on one computer only, so nobody else can choose. Change who can read it first.");
  }
  if (d.status.state !== "needsYou") throw new Refusal("invalid_transition", "The decision is not waiting for its answer, so nothing can be chosen now.");
  const state = togetherState(d, stale);
  const t = d.together;
  const needDecider = () => {
    if (!same(d.decider, who)) throw new Refusal("not_the_decider", `Only the decider, ${d.decider}, may do this.`);
    if (state === "overrideAsked" || state === "overrideAgreed") {
      throw new Refusal("invalid_transition", "An override is asked for, so nobody can be involved or taken out until it is settled.");
    }
  };
  const needParty = (): Together => {
    if (!t) throw new Refusal("invalid_transition", "No colleague is involved in this decision, so its decider answers it alone.");
    if (!has(parties(d), who)) throw new Refusal("not_allowed", `Only ${names(parties(d))} decide this.`);
    return t;
  };
  const note = (text: string | null) => text?.trim() || null;
  switch (step.step) {
    case "involve": {
      needDecider();
      const person = people.find((p) => same(p.login, step.login));
      if (has(parties(d), step.login)) throw new Refusal("invalid_input", `${step.login} is involved already.`, "login");
      if (!person) throw new Refusal("invalid_input", `${step.login} is not on the list of people who may sign in, so could not choose.`, "login");
      const base = t ?? { colleagues: [], choices: [], textChangedAt: now };
      return { ...d, together: { ...base, colleagues: [...base.colleagues, { login: person.login, involvedAt: now }] } };
    }
    case "remove": {
      needDecider();
      if (!t || !t.colleagues.some((c) => same(c.login, step.login))) throw new Refusal("invalid_input", `${step.login} is not involved.`, "login");
      if (choiceOf(t, step.login)) throw new Refusal("invalid_transition", `${step.login} has already chosen, so they cannot be taken out.`);
      const colleagues = t.colleagues.filter((c) => !same(c.login, step.login));
      return { ...d, together: colleagues.length ? { ...t, colleagues } : null };
    }
    case "choose": {
      const held = needParty();
      const answer: Answer = step.answer.kind === "other" ? { kind: "other", text: step.answer.text.trim() } : step.answer;
      if (answer.kind === "other" && !answer.text) throw new Refusal("invalid_input", "The answer is empty.", "answer.text");
      if (answer.kind === "option" && !d.options.some((o) => o.id === answer.option)) {
        throw new Refusal("invalid_input", `The decision has no option ${answer.option}.`, "answer.option");
      }
      const choice: Choice = { by: parties(d).find((p) => same(p, who)) ?? who, answer, note: note(step.note), at: now };
      const choices = choiceOf(held, who) ? held.choices.map((c) => (same(c.by, who) ? choice : c)) : [...held.choices, choice];
      return { ...d, together: { ...held, choices } };
    }
    case "askOverride": {
      const held = needParty();
      const problem = overrideProblem(d, step.option, stale);
      if (problem) throw new Refusal("invalid_transition", problem);
      if (state === "overrideAsked" || state === "overrideAgreed") {
        throw new Refusal("invalid_transition", `${held.overrideAsked?.by} has already asked for an override, and it still waits for answers.`);
      }
      if (!step.reason.trim()) throw new Refusal("invalid_input", "The reason is empty.", "reason");
      const against = overruledBy(d, step.option);
      const needs = people.some((p) => p.cto && has(against, p.login)) ? OVERRIDE_NEEDS_FOR_CTO : OVERRIDE_NEEDS;
      const asked = people.filter((p) => p.overrides && !same(p.login, who) && !has(against, p.login)).map((p) => p.login);
      if (asked.length < needs) {
        throw new Refusal(
          "invalid_transition",
          `This override needs ${needs} people of the override group to agree, and only ${asked.length} can: not you, nor anyone it goes against. An admin says who is in the group, in Settings.`,
        );
      }
      return { ...d, together: { ...held, overrideAsked: { option: step.option, by: who, reason: step.reason.trim(), at: now, needs, asked, answers: [] } } };
    }
    case "answerOverride": {
      const asked = t?.overrideAsked;
      if (!t || !asked) throw new Refusal("invalid_transition", "No override is asked for now.");
      if (!has(asked.asked, who)) throw new Refusal("not_allowed", `Only ${names(asked.asked)} can answer this override.`);
      const problem = overrideProblem(d, asked.option, stale);
      if (problem) throw new Refusal("invalid_transition", problem);
      const answer = { by: who, agrees: step.agrees, note: note(step.note), at: now };
      return { ...d, together: { ...t, overrideAsked: { ...asked, answers: [...asked.answers.filter((a) => !same(a.by, who)), answer] } } };
    }
    case "makeFinal":
      return d;
  }
}

/** The answer a party makes final now, or why nobody can. */
export function finalOf(d: Decision, who: Login, stale: StaleReason[]): Answer {
  if (!d.together) throw new Refusal("invalid_transition", "No colleague is involved in this decision, so its decider answers it alone.");
  if (!has(parties(d), who)) throw new Refusal("not_allowed", `Only ${names(parties(d))} decide this.`);
  const state = togetherState(d, stale);
  const answer = finalAnswer(d, state);
  if (answer) return answer;
  if (state === "waiting") throw new Refusal("invalid_transition", `It still waits for the choice of ${names(stillToChoose(d))}.`);
  throw new Refusal(
    "invalid_transition",
    "It is a deadlock: not everyone chose the same. Someone changes their choice, or the override group agrees to an override.",
  );
}

/** Core's `answered_by`. */
export function answeredBy(d: Decision): string {
  const t = d.together;
  const answer = d.outcome?.answer;
  if (!t || !answer) return d.decider;
  const against = t.choices.filter((c) => !sameAnswer(c.answer, answer)).map((c) => c.by);
  if (against.length === 0) return `${names(parties(d))} together`;
  const lost = answer.kind === "option" ? overruledBy(d, answer.option) : [];
  return `${names(parties(d).filter((p) => !has(lost, p)))}, over ${names(against)}'s choice`;
}
