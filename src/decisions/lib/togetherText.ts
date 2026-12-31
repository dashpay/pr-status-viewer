// The words of deciding together. The labels are core's (`TogetherState::label`);
// a test compares them.

import type { Decision, Login, TogetherState, TogetherView } from "../types";
import { answerText, sameLogin } from "./text";

export const TOGETHER_LABEL: Record<TogetherState, string> = {
  waiting: "Waiting for a choice",
  agreed: "Everyone agrees",
  deadlock: "Deadlock",
  overrideAsked: "Override asked for",
  overrideAgreed: "Override agreed",
};

/** "you", "you and ana", "ana, bob and eve". */
export function people(who: readonly Login[], me: Login | null): string {
  const all = who.map((one) => (sameLogin(one, me) ? "you" : one));
  if (all.length < 2) return all[0] ?? "nobody";
  return `${all.slice(0, -1).join(", ")} and ${all[all.length - 1]}`;
}

/** The decider and the colleagues, the decider first. */
export function partiesOf(d: Decision): Login[] {
  return [d.decider, ...(d.together?.colleagues.map((c) => c.login) ?? [])];
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** Where it stands and what comes next, as one or two sentences. */
export function togetherSentence(d: Decision, view: TogetherView, me: Login | null): string {
  const asked = d.together?.overrideAsked;
  switch (view.state) {
    case "waiting": {
      const who = view.waitingFor;
      const verb = who.length === 1 && !sameLogin(who[0], me) ? "has" : "have";
      return `${capital(people(who, me))} ${verb} not chosen yet. A choice is not final, and nothing runs because of it.`;
    }
    case "agreed":
      return "Everyone chose the same. Any of you can make the final decision.";
    case "deadlock":
      return "Not everyone chose the same. Someone changes their choice, or an override decides it.";
    case "overrideAsked": {
      const agreed = asked?.answers.filter((a) => a.agrees).length ?? 0;
      return `${capital(people([asked?.by ?? ""], me))} asked to make option ${asked?.option} final. ${agreed} of the ${asked?.needs} needed agreed so far.`;
    }
    case "overrideAgreed":
      return `Enough people agreed to make option ${asked?.option} final. Any of you can make the final decision.`;
  }
}

/** How the final decision came about, for "The answer" of one that was taken together. */
export function howDecided(d: Decision, me: Login | null): string | null {
  if (!d.together || !d.outcome) return null;
  const answer = d.outcome.answer;
  const against = d.together.choices.filter((c) => answerText(c.answer, d) !== answerText(answer, d)).map((c) => c.by);
  if (against.length === 0) return `Everyone agreed: ${people(partiesOf(d), me)}.`;
  const agreed = d.together.overrideAsked?.answers.filter((a) => a.agrees).map((a) => a.by) ?? [];
  return `An override, against the choice of ${people(against, me)}. ${capital(people(agreed, me))} agreed to it.`;
}
