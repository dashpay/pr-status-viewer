// "Why it slipped" on an epic's page, to be read in a minute: the level in
// words, then where it slipped first and what held it up (the earliest first,
// each with the chain of who waited on whom), then who waits on whose answer
// now, then what happened, oldest first: the dates that moved, by how much and
// who moved them, the dates that passed, and what people said about why.
//
// Nothing here decides a rule. The level, the causes and their order, the
// waits and every event are the backend's `EpicSlip`, shown as it is sent.
// Every id opens its page.

import { useId, useMemo } from "react";
import type { EpicSlip, SlipCause, SlipDecision, SlipEvent, SlipExpectation, SlipLevel, SlipWait } from "../types";
import { TROUBLE_LABEL } from "../lib/expectationText";
import {
  SLIP_LEVEL_LABEL,
  SLIP_LEVEL_SENTENCE,
  causeFacts,
  chainText,
  decisionWhyText,
  eventNote,
  eventSubject,
  eventText,
  onDayText,
  slipSummary,
  waitSubject,
  waitText,
} from "../lib/slipText";
import { exactLocal, relativeAgo } from "../../lib/format";
import { StandingPill } from "./Marks";
import "./WhyItSlipped.css";

interface Opens {
  onOpenDecision(id: string): void;
  onOpenQuestion(id: string): void;
  onOpenExpectation(id: string): void;
}

export interface WhyItSlippedProps extends Opens {
  slip: EpicSlip;
  me: string | null;
  now: number;
}

/** How an epic stands by what is tied to it, in core's words: "Late", "At risk", "Met late", "On track", "No dates". */
function SlipLevelPill({ level }: { level: SlipLevel }) {
  return <span className={`pill dl-slip ${level}`}>{SLIP_LEVEL_LABEL[level]}</span>;
}

/** The id as a link to its page: an expectation, a question or a decision, by its prefix. */
function Ref({ id, ...opens }: { id: string } & Opens) {
  const open = id.startsWith("E-") ? opens.onOpenExpectation : id.startsWith("Q-") ? opens.onOpenQuestion : opens.onOpenDecision;
  return (
    <button type="button" className="dl-textlink mono ws-ref" onClick={() => open(id)}>
      {id}
    </button>
  );
}

export function WhyItSlipped({ slip, me, now, ...opens }: WhyItSlippedProps) {
  const titleId = useId();
  const lookup = useMemo(() => new Map<string, SlipExpectation>(slip.expectations.map((e) => [e.id, e])), [slip]);
  const decisions = useMemo(() => new Map<string, SlipDecision>(slip.decisions.map((d) => [d.id, d])), [slip]);
  const summary = slipSummary(slip.causes);

  return (
    <section className="dl-section ws" aria-labelledby={titleId} data-ws-level={slip.level}>
      <h3 className="dl-section__title" id={titleId}>
        Why it slipped
      </h3>
      <p className="ws-level">
        <SlipLevelPill level={slip.level} />
        <span>
          {SLIP_LEVEL_SENTENCE[slip.level]}
          {summary && <> {summary}</>}
        </span>
      </p>

      {slip.causes.length > 0 && (
        <div className="ws-part" role="group" aria-label="Where it slipped first">
          <h4 className="ws-part__title">Where it slipped first</h4>
          <ol className="ws-causes">
            {slip.causes.map((cause) => (
              <Cause key={`${cause.kind}-${cause.kind === "expectation" ? cause.expectation : cause.decision}`} cause={cause} lookup={lookup} decisions={decisions} me={me} {...opens} />
            ))}
          </ol>
        </div>
      )}

      {slip.waits.length > 0 && (
        <div className="ws-part" role="group" aria-label="Who waits on whom">
          <h4 className="ws-part__title">Who waits on whom</h4>
          <ul className="ws-waits">
            {slip.waits.map((wait) => (
              <Wait key={waitSubject(wait)} wait={wait} me={me} now={now} {...opens} />
            ))}
          </ul>
        </div>
      )}

      {slip.events.length > 0 && (
        <div className="ws-part" role="group" aria-label="What happened">
          <h4 className="ws-part__title">What happened</h4>
          <ol className="ws-events">
            {slip.events.map((event, index) => (
              <Event key={`${index}-${event.kind}-${eventSubject(event)}`} event={event} me={me} {...opens} />
            ))}
          </ol>
        </div>
      )}

      {slip.truncated && <p className="dim ex-none">There is more than this shows: a chain goes deeper, or the oldest events were left out.</p>}
    </section>
  );
}

function Cause({
  cause,
  lookup,
  decisions,
  me,
  ...opens
}: { cause: SlipCause; lookup: ReadonlyMap<string, SlipExpectation>; decisions: ReadonlyMap<string, SlipDecision>; me: string | null } & Opens) {
  const facts = causeFacts(cause, lookup, decisions).join(" · ");
  if (cause.kind === "expectation") {
    const e = lookup.get(cause.expectation);
    const chain = cause.chain.length > 1 ? chainText(cause.chain, lookup, me) : null;
    return (
      <li className="ws-cause" data-ws-cause={cause.expectation}>
        <div className="ws-cause__head">
          <Ref id={cause.expectation} {...opens} />
          {e && <StandingPill standing={e.standing} />}
          <span className="dim ws-cause__when" title={exactLocal(cause.at) ?? undefined}>
            Slipped {onDayText(cause.at)}
          </span>
        </div>
        {e && <p className="ws-cause__what selectable">{e.what}</p>}
        {facts && <p className="ws-cause__facts dim">{facts}</p>}
        {e && e.troubles.length > 0 && <p className="ws-cause__facts">{e.troubles.map((t) => TROUBLE_LABEL[t]).join(" ")}</p>}
        {chain && <p className="ws-cause__chain">{chain}</p>}
      </li>
    );
  }
  const d = decisions.get(cause.decision);
  return (
    <li className="ws-cause" data-ws-cause={cause.decision}>
      <div className="ws-cause__head">
        <Ref id={cause.decision} {...opens} />
        <span className="dl-tag">Decision</span>
        <span className="dim ws-cause__when" title={exactLocal(cause.at) ?? undefined}>
          Held it up from {onDayText(cause.at)}
        </span>
      </div>
      {d && <p className="ws-cause__what selectable">{d.question}</p>}
      {facts && <p className="ws-cause__facts dim">{facts}</p>}
      {d && <p className="ws-cause__chain">{decisionWhyText(d)}</p>}
    </li>
  );
}

function Wait({ wait, me, now, ...opens }: { wait: SlipWait; me: string | null; now: number } & Opens) {
  const since = relativeAgo(wait.since, now);
  return (
    <li className="ws-wait" data-ws-wait={waitSubject(wait)}>
      <span className="ws-wait__head">
        <Ref id={waitSubject(wait)} {...opens} />
        <span>{waitText(wait, me)}</span>
        {since && (
          <span className="dim" title={exactLocal(wait.since) ?? undefined}>
            {wait.about.kind === "decision" ? `open since ${since}` : `since ${since}`}
          </span>
        )}
        {wait.overdue && <span className="dl-tag dl-overdue">{wait.about.kind === "decision" ? "Past the day it was needed by" : "Answer overdue"}</span>}
      </span>
      <span className="ws-wait__what dim selectable">{wait.what}</span>
    </li>
  );
}

function Event({ event, me, ...opens }: { event: SlipEvent; me: string | null } & Opens) {
  const note = eventNote(event);
  return (
    <li className="ws-event" data-ws-event={event.kind}>
      <time className="ws-event__when dim" dateTime={event.at} title={exactLocal(event.at) ?? undefined}>
        {onDayText(event.at)}
      </time>
      <span className="ws-event__body">
        <span className="ws-event__line">
          <Ref id={eventSubject(event)} {...opens} /> <span className="ws-event__text">{eventText(event, me)}</span>
        </span>
        {note && <span className="ws-event__note selectable">“{note}”</span>}
      </span>
    </li>
  );
}
