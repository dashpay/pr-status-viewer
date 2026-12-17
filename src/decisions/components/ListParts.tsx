// Parts every Decisions list shares: the toolbar above it, the calm empty
// line, a heading over a part of it, a section that folds, and the keys that
// move between rows.

import { useId, useState, type KeyboardEvent, type ReactNode } from "react";
import { focusIsBusy } from "../../lib/keys";
import "./ListParts.css";

/** A bar above a list, like the pull request toolbar: what it holds on the left, actions on the right. */
export function Toolbar({ children, actions }: { children?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="dl-toolbar">
      <div className="dl-toolbar__main">{children}</div>
      {actions && <div className="dl-toolbar__actions">{actions}</div>}
    </div>
  );
}

/** One calm sentence where a list has nothing. */
export function EmptyLine({ children }: { children: ReactNode }) {
  return (
    <p className="dl-empty" role="status">
      {children}
    </p>
  );
}

/** A heading over a part of a list that is always shown: its name and how many rows it has. */
export function ListHead({ id, title, count }: { id: string; title: string; count: number }) {
  return (
    <h3 className="dl-listhead" id={id}>
      <span className="dl-fold__title">{title}</span> <span className="dl-fold__count">{count}</span>
    </h3>
  );
}

/** A section with a heading that folds it away. Folded by default when `folded`. */
export function FoldSection({
  title,
  hint,
  count,
  folded = true,
  children,
}: {
  title: string;
  hint?: string;
  count: number;
  folded?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(!folded);
  const id = useId();
  return (
    <section className="dl-fold" aria-labelledby={`${id}-head`}>
      <h3 className="dl-fold__head" id={`${id}-head`}>
        <button type="button" className="dl-fold__toggle" aria-expanded={open} aria-controls={id} onClick={() => setOpen((o) => !o)}>
          <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true" className="dl-fold__chevron">
            <path d="M3.5 2 L7 5 L3.5 8" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          <span className="dl-fold__title">{title}</span>{" "}
          <span className="dl-fold__count">{count}</span>
          {hint && (
            <>
              <span className="sr-only">,</span> <span className="dl-fold__hint dim">{hint}</span>
            </>
          )}
        </button>
      </h3>
      {open && (
        <div id={id} className="dl-fold__body">
          {children}
        </div>
      )}
    </section>
  );
}

/**
 * Arrow keys and j/k move between the rows of a list (elements marked
 * `data-dl-row`), as in the pull request list. Enter opens: rows are buttons.
 */
export function onRowKeys(e: KeyboardEvent<HTMLElement>): void {
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  const target = e.target as HTMLElement;
  if (focusIsBusy(target) && !target.matches("[data-dl-row]")) return;
  const down = e.key === "ArrowDown" || e.key === "j";
  const up = e.key === "ArrowUp" || e.key === "k";
  if (!down && !up) return;
  const rows = Array.from(e.currentTarget.querySelectorAll<HTMLElement>("[data-dl-row]"));
  if (rows.length === 0) return;
  e.preventDefault();
  const i = rows.indexOf(document.activeElement as HTMLElement);
  const next = i < 0 ? (down ? 0 : rows.length - 1) : Math.max(0, Math.min(rows.length - 1, i + (down ? 1 : -1)));
  rows[next].focus();
  rows[next].scrollIntoView?.({ block: "nearest" });
}
