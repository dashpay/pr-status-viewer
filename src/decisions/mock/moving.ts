// The mock's port of core's `moving.rs`: what to look at before a local
// decision is moved to the team's register. Its test reads core's list of
// words and its sentences, and fails when they differ.

import type { Decision, DecisionId, MoveWarnings, Visibility } from "../types";
import { LEVEL_LABEL } from "../lib/text";

/** Core's `SIGNS`: the start of a word, or of the last word of a phrase. */
export const SIGNS: readonly string[] = [
  "security",
  "insecure",
  "vulnerab",
  "exploit",
  "attack",
  "malicious",
  "finding",
  "audit",
  "pentest",
  "penetration test",
  "cve",
  "ghsa",
  "advisory",
  "advisories",
  "zero day",
  "0 day",
  "0day",
  "unpatched",
  "denial of service",
  "steal",
  "stolen",
  "theft",
  "leak",
  "secret",
  "confidential",
  "embargo",
  "disclos",
  "undisclos",
  "nonpublic",
  "non public",
  "not public",
  "isnt public",
  "not yet public",
  "not made public",
  "not been made public",
  "before it is public",
  "until it is public",
  "keep private",
  "keep this private",
  "do not share",
  "dont share",
];

/** Core's `texts`, without the briefs of work not started and the lines for threads. */
function texts(d: Decision): { place: string; text: string }[] {
  const all = [
    { place: "the question", text: d.question },
    { place: "why it matters", text: d.whyItMatters },
  ];
  if (d.area) all.push({ place: "the area", text: d.area });
  for (const o of d.options) {
    all.push({ place: `option ${o.id}, its title`, text: o.title }, { place: `option ${o.id}, what it means`, text: o.whatItMeans });
    o.pros.forEach((text, i) => all.push({ place: `option ${o.id}, pro ${i + 1}`, text }));
    o.cons.forEach((text, i) => all.push({ place: `option ${o.id}, con ${i + 1}`, text }));
    all.push({ place: `option ${o.id}, what happens next`, text: o.whatHappensNext });
  }
  if (d.authorPick) all.push({ place: "the reason for the author's pick", text: d.authorPick.reason });
  return all;
}

/** Core's `as_words`: lower case, one space between words. */
const asWords = (text: string) => ` ${text.toLowerCase().replace(/['’]/g, "").split(/[^\p{L}\p{N}]+/u).filter(Boolean).join(" ")} `;

/** Core's `MovePreview::for_readers`, as the app hands it on (`MoveWarnings`). */
export function moveWarnings(d: Decision, to: Visibility): MoveWarnings {
  // A restricted one may name restricted ones; the whole team's may not.
  const hidden = (id: DecisionId) => id.startsWith("L-") || (to === "team" && id.startsWith("S-"));
  const staysBehind: string[] = [];
  if (d.importance.overridden) {
    staysBehind.push(`The importance set by hand (${LEVEL_LABEL[d.importance.overridden.level]}). The team's register works it out from the links.`);
  }
  if (d.status.state === "deferred") {
    const until = d.status.until.kind === "date" ? d.status.until.at.slice(0, 10) : d.status.until.name.trim();
    staysBehind.push(`That it is put aside until ${until}. In the team's register it waits for its decider at once.`);
  }
  for (const link of d.links) {
    if (link.target.kind !== "decision" || !hidden(link.target.decision)) continue;
    staysBehind.push(`The link that it ${link.direction === "blocks" ? "blocks" : "is blocked by"} ${link.target.decision}.`);
  }
  for (const other of d.linkedDecisions) if (hidden(other)) staysBehind.push(`That its answer must agree with ${other}'s.`);

  const mentions: MoveWarnings["mentions"] = [];
  const securitySigns: MoveWarnings["securitySigns"] = [];
  for (const { place, text } of texts(d)) {
    const named = new Set([...text.matchAll(/(?<![\p{L}\p{N}_-])([LlS]-[1-9]\d*)(?![\p{L}\p{N}_])/gu)].map((m) => m[1].toUpperCase()));
    for (const decision of named) if (hidden(decision)) mentions.push({ place, decision });
    const words = asWords(text);
    for (const sign of SIGNS) {
      const start = words.indexOf(` ${sign}`);
      if (start < 0) continue;
      // From the start of the first word to the end of the last.
      const found = words.slice(start + 1, words.indexOf(" ", start + 1 + sign.length));
      if (!securitySigns.some((s) => s.place === place && s.words === found)) securitySigns.push({ place, words: found });
    }
  }
  return { id: d.id, version: d.version, staysBehind, mentions, securitySigns };
}
