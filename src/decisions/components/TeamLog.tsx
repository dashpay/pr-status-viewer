// The team log: every decision anyone took, newest first: the question, the
// answer, the reason, who and when. Filters by person, project, area, date
// range and text (on a phone all but the text are behind "More filters", so
// that they do not fill the screen); "Show more" pages back. A local decision appears only
// for its own decider, with its tag.

import { useEffect, useId, useRef, useState } from "react";
import { NO_LOG_FILTERS, useDecisions, type LogFilters } from "../state/store";
import type { LogEntry } from "../types";
import { exactLocal, relativeAgo } from "../../lib/format";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { useOpenDecision } from "../useNav";
import { isLocal, isRestricted } from "../lib/text";
import { EmptyLine, onRowKeys } from "./ListParts";
import { LocalTag, RestrictedTag } from "./Marks";
import "./TeamLog.css";

/** How long typing waits before the log is asked again. */
export const FILTER_DELAY_MS = 300;

/** The reason given with an answer: the outcome's note, which the decided event carries. */
export function noteOf(entry: LogEntry): string | null {
  const detail = entry.event.detail as { note?: unknown } | null;
  return detail && typeof detail.note === "string" && detail.note.trim() ? detail.note.trim() : null;
}

/** "Answered: option B, "Rename it now"." without its lead word. */
export function answeredText(entry: LogEntry): string {
  return entry.event.summary.replace(/^Answered:\s*/, "").replace(/\.$/, "");
}

export function TeamLog() {
  const log = useDecisions((s) => s.log);
  const loadLog = useDecisions((s) => s.loadLog);
  const loadMore = useDecisions((s) => s.loadMoreLog);
  const openDecision = useOpenDecision();
  const now = useNow();
  const [filters, setFilters] = useState<LogFilters>(log.filters);
  const first = useRef(true);
  const isPhone = useIsPhone();
  // Filters already in use are never hidden.
  const [showAll, setShowAll] = useState(() => Object.entries(log.filters).some(([key, v]) => key !== "text" && v.trim() !== ""));
  const allFilters = !isPhone || showAll;

  // The first visit reads the log; later edits of the filters wait for typing to pause.
  useEffect(() => {
    if (first.current) {
      first.current = false;
      if (!log.loaded) void loadLog(filters);
      return;
    }
    const t = setTimeout(() => void loadLog(filters), FILTER_DELAY_MS);
    return () => clearTimeout(t);
    // Only the filters drive this.
  }, [filters]);

  const set = (key: keyof LogFilters) => (value: string) => setFilters((f) => ({ ...f, [key]: value }));
  const filtered = Object.values(filters).some((v) => v.trim() !== "");

  return (
    <section className="dl-screen" aria-label="Team log" onKeyDown={onRowKeys}>
      <form className="dl-filters" role="search" aria-label="Filter the team log" onSubmit={(e) => e.preventDefault()}>
        <FilterField label="Search" value={filters.text} onChange={set("text")} placeholder="Words in the question or answer" wide />
        {isPhone && (
          <button type="button" className="btn dl-filters__more" aria-expanded={showAll} onClick={() => setShowAll((on) => !on)}>
            {showAll ? "Fewer filters" : "More filters"}
          </button>
        )}
        {allFilters && (
          <>
            <FilterField label="Person" value={filters.person} onChange={set("person")} placeholder="GitHub login" />
            <FilterField label="Project" value={filters.project} onChange={set("project")} placeholder="owner/name" />
            <FilterField label="Area" value={filters.area} onChange={set("area")} placeholder="sdk" />
            <FilterField label="From" value={filters.from} onChange={set("from")} type="date" />
            <FilterField label="To" value={filters.to} onChange={set("to")} type="date" />
          </>
        )}
        {filtered && (
          <button type="button" className="btn ghost dl-filters__clear" onClick={() => setFilters(NO_LOG_FILTERS)}>
            Clear filters
          </button>
        )}
      </form>
      {log.error && (
        <p className="dialog-error dl-log__error" role="alert">
          {log.error}
        </p>
      )}
      {log.loaded && log.entries.length === 0 && !log.loading ? (
        <EmptyLine>{filtered ? "No answers match these filters." : "No decision has been answered yet."}</EmptyLine>
      ) : (
        <ol className="dl-log" aria-label="Answers" aria-busy={log.loading || undefined}>
          {log.entries.map((entry) => (
            <LogRow key={entry.event.id} entry={entry} now={now} onOpen={(id) => openDecision(id, { kind: "log" })} />
          ))}
        </ol>
      )}
      <div className="dl-log__foot">
        {log.loading ? (
          <span className="dim" role="status">
            Loading…
          </span>
        ) : (
          log.cursor && (
            <button type="button" className="btn" onClick={() => void loadMore()}>
              Show more
            </button>
          )
        )}
      </div>
    </section>
  );
}

function FilterField({
  label,
  value,
  onChange,
  placeholder,
  type = "text",
  wide = false,
}: {
  label: string;
  value: string;
  onChange(value: string): void;
  placeholder?: string;
  type?: "text" | "date";
  wide?: boolean;
}) {
  const id = useId();
  return (
    <div className={`dl-filters__field${wide ? " wide" : ""}`}>
      <label className="dl-filters__label" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        className="input"
        type={type === "date" ? "date" : "search"}
        value={value}
        placeholder={placeholder}
        autoComplete="off"
        spellCheck={false}
        onChange={(e) => onChange(e.target.value)}
      />
    </div>
  );
}

function LogRow({ entry, now, onOpen }: { entry: LogEntry; now: number; onOpen(id: string): void }) {
  const e = entry.event;
  const note = noteOf(entry);
  // A line of the log holds only the id, whose letter says the type.
  const kept = { id: e.decision, visibility: "team" as const };
  return (
    <li className="dl-log__row">
      <button type="button" className="dl-log__open" data-dl-row={e.decision} onClick={() => onOpen(e.decision)}>
        <span className="dl-log__question">
          <span className="mono dl-log__id">{e.decision}</span> {entry.question}
        </span>
        {isLocal(kept) && <LocalTag />}
        {isRestricted(kept) && <RestrictedTag />}
      </button>
      <p className="dl-log__answer">
        Chose <strong className="selectable">{answeredText(entry)}</strong>
      </p>
      {note && <p className="dl-log__note selectable">{note}</p>}
      <p className="dl-log__meta dim">
        {e.who.login} · <span title={exactLocal(e.at) ?? undefined}>{relativeAgo(e.at, now)}</span>
        {(entry.project || entry.area) && <> · {[entry.project, entry.area].filter(Boolean).join(" · ")}</>}
      </p>
    </li>
  );
}
