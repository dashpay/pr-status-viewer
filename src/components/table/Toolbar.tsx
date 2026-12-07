// Filter field, Group and Sort controls, and the "By subcrate" box that
// splits each project group by subcrate. Sits above the list and does not scroll.
// On a phone, PhoneToolbar: the filter field and a button that opens Group,
// Sort and "By subcrate" in a sheet.

import { useState, type RefObject } from "react";
import { useApp, type GroupBy, type SortBy } from "../../state/store";
import { Dialog } from "../ui/Dialog";

interface ToolbarProps {
  inputRef: RefObject<HTMLInputElement | null>;
  /** Esc in the filter: clear it and return to the list. */
  onEscape(): void;
}

export const GROUPS: { value: GroupBy; label: string }[] = [
  { value: "project", label: "Project" },
  { value: "status", label: "Status" },
];

export const SORTS: { value: SortBy; label: string }[] = [
  { value: "finishesFirst", label: "Finishes first" },
  { value: "updated", label: "Updated" },
];

/** Tooltip of the subcrate box while grouping by status, when it has no effect. */
export const SUBCRATE_DISABLED_HINT = "Group by project to split by subcrate";

export function Toolbar({ inputRef, onEscape }: ToolbarProps) {
  const query = useApp((s) => s.query);
  const setQuery = useApp((s) => s.setQuery);
  const groupBy = useApp((s) => s.groupBy);
  const setGroupBy = useApp((s) => s.setGroupBy);
  const sortBy = useApp((s) => s.sortBy);
  const setSortBy = useApp((s) => s.setSortBy);
  const bySubcrate = useApp((s) => s.bySubcrate);
  const setBySubcrate = useApp((s) => s.setBySubcrate);
  const subcrateOff = groupBy !== "project";
  const subcrateHint = subcrateOff
    ? SUBCRATE_DISABLED_HINT
    : bySubcrate
      ? "Show each project's pull requests in one list"
      : "Split each project into one list per subcrate (the scope in the title)";

  return (
    <div className="pr-toolbar">
      <div className="pr-toolbar__filter">
        <input
          ref={inputRef}
          className="input"
          type="search"
          placeholder="Filter pull requests"
          aria-label="Filter pull requests"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.preventDefault();
              onEscape();
            }
          }}
          spellCheck={false}
          autoComplete="off"
        />
        {!query && (
          <span className="kbd pr-toolbar__hint" aria-hidden="true">
            /
          </span>
        )}
      </div>
      <span className="pr-toolbar__spacer" />
      <span className="dim" id="pr-toolbar-group">
        Group
      </span>
      <div className="seg" role="group" aria-labelledby="pr-toolbar-group">
        {GROUPS.map((g) => (
          <button key={g.value} type="button" aria-pressed={groupBy === g.value} onClick={() => setGroupBy(g.value)}>
            {g.label}
          </button>
        ))}
      </div>
      <span className="dim" id="pr-toolbar-sort">
        Sort
      </span>
      <div className="seg" role="group" aria-labelledby="pr-toolbar-sort">
        {SORTS.map((s) => (
          <button key={s.value} type="button" aria-pressed={sortBy === s.value} onClick={() => setSortBy(s.value)}>
            {s.label}
          </button>
        ))}
      </div>
      {/* The label keeps its tooltip while the box is disabled (a disabled
          control shows none of its own). */}
      <label className={subcrateOff ? "pr-toolbar__box is-disabled" : "pr-toolbar__box"} title={subcrateHint}>
        <input
          type="checkbox"
          checked={bySubcrate}
          disabled={subcrateOff}
          aria-describedby={subcrateOff ? "pr-toolbar-subcrate-hint" : undefined}
          onChange={(e) => setBySubcrate(e.target.checked)}
        />
        By subcrate
      </label>
      {subcrateOff && (
        <span id="pr-toolbar-subcrate-hint" hidden>
          {SUBCRATE_DISABLED_HINT}
        </span>
      )}
    </div>
  );
}

/**
 * The phone's toolbar: the filter field across the width, and one button
 * that opens Group, Sort and "By subcrate" in a sheet (they do not fit
 * beside it, and are changed far less often than the filter).
 */
export function PhoneToolbar({ inputRef, onEscape }: ToolbarProps) {
  const query = useApp((s) => s.query);
  const setQuery = useApp((s) => s.setQuery);
  const groupBy = useApp((s) => s.groupBy);
  const sortBy = useApp((s) => s.sortBy);
  const [open, setOpen] = useState(false);
  const summary = `${GROUPS.find((g) => g.value === groupBy)?.label} · ${SORTS.find((s) => s.value === sortBy)?.label}`;

  return (
    <div className="pr-toolbar pr-toolbar--phone">
      <div className="pr-toolbar__filter">
        <input
          ref={inputRef}
          className="input"
          type="search"
          enterKeyHint="search"
          placeholder="Filter pull requests"
          aria-label="Filter pull requests"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.preventDefault();
              onEscape();
            } else if (e.key === "Enter") {
              // "Search" on the on-screen keyboard: put it away, the list is already filtered.
              e.currentTarget.blur();
            }
          }}
          spellCheck={false}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
        />
        {query && (
          <button
            type="button"
            className="pr-toolbar__clear"
            aria-label="Clear filter"
            onClick={() => {
              setQuery("");
              inputRef.current?.focus();
            }}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
              <circle cx="8" cy="8" r="7" fill="currentColor" opacity="0.35" />
              <path d="M5.5 5.5l5 5M10.5 5.5l-5 5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
            </svg>
          </button>
        )}
      </div>
      <button
        type="button"
        className="btn pr-toolbar__options"
        aria-haspopup="dialog"
        aria-label={`Group and sort: ${summary}`}
        onClick={() => setOpen(true)}
      >
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <path d="M2 4h12M4 8h8M6 12h4" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </svg>
        <span>Sort</span>
      </button>
      {open && <ListOptionsSheet onClose={() => setOpen(false)} />}
    </div>
  );
}

/** Group, Sort and "By subcrate", as large choices in a sheet. */
function ListOptionsSheet({ onClose }: { onClose(): void }) {
  const groupBy = useApp((s) => s.groupBy);
  const setGroupBy = useApp((s) => s.setGroupBy);
  const sortBy = useApp((s) => s.sortBy);
  const setSortBy = useApp((s) => s.setSortBy);
  const bySubcrate = useApp((s) => s.bySubcrate);
  const setBySubcrate = useApp((s) => s.setBySubcrate);
  const subcrateOff = groupBy !== "project";

  return (
    <Dialog title="Group and sort" onClose={onClose} size="sm">
      <div className="dialog-body list-options">
        <span className="dialog-label" id="list-options-group">
          Group
        </span>
        <div className="seg list-options__seg" role="group" aria-labelledby="list-options-group">
          {GROUPS.map((g) => (
            <button key={g.value} type="button" aria-pressed={groupBy === g.value} onClick={() => setGroupBy(g.value)}>
              {g.label}
            </button>
          ))}
        </div>
        <span className="dialog-label" id="list-options-sort">
          Sort
        </span>
        <div className="seg list-options__seg" role="group" aria-labelledby="list-options-sort">
          {SORTS.map((s) => (
            <button key={s.value} type="button" aria-pressed={sortBy === s.value} onClick={() => setSortBy(s.value)}>
              {s.label}
            </button>
          ))}
        </div>
        <label className={subcrateOff ? "list-options__box is-disabled" : "list-options__box"}>
          <input
            type="checkbox"
            checked={bySubcrate}
            disabled={subcrateOff}
            onChange={(e) => setBySubcrate(e.target.checked)}
          />
          <span>
            By subcrate
            <span className="list-options__hint dim">
              {subcrateOff ? SUBCRATE_DISABLED_HINT : "One list per subcrate (the scope in the title)"}
            </span>
          </span>
        </label>
      </div>
      <div className="dialog-actions">
        <button type="button" className="btn primary" onClick={onClose}>
          Done
        </button>
      </div>
    </Dialog>
  );
}
