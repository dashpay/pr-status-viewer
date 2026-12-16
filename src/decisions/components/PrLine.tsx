// Pull requests and outside links inside the Decisions area. A pull request
// that is in the app's snapshot is drawn with the pull request lists' own row
// (a card on a phone, opening the same detail screen); one that is not is a
// plain link with what is known of it.

import { useMemo, useState, type MouseEvent, type ReactNode } from "react";
import { useApp } from "../../state/store";
import { allPrs } from "../../lib/select";
import { useIsPhone } from "../../lib/layout";
import { useNow } from "../../lib/useNow";
import { PrRow } from "../../components/table/PrRow";
import { PrCard } from "../../components/table/PrCard";
import { PhoneDetail } from "../../components/table/PhoneDetail";
import { useDecisions } from "../state/store";
import type { PullRequestState } from "../types";
import { githubUrl } from "../lib/text";
import "./PrLine.css";

/** A link that leaves the app: the system browser in the app, a new tab on the web page. */
export function ExternalLink({ href, children, className }: { href: string; children: ReactNode; className?: string }) {
  const inApp = useDecisions((s) => s.mode === "app");
  const openUrl = useApp((s) => s.openUrl);
  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (!inApp) return;
    e.preventDefault();
    void openUrl(href);
  };
  return (
    <a className={className ? `dl-link ${className}` : "dl-link"} href={href} target="_blank" rel="noopener noreferrer" onClick={onClick}>
      {children}
    </a>
  );
}

const STATE_TEXT: Record<PullRequestState, string> = { open: "Open", merged: "Merged", closed: "Closed" };

const noRef = () => undefined;

/** One pull request: the list's row when the app knows it, else a link. */
export function PrLine({
  repo,
  number,
  title,
  state,
}: {
  repo: string;
  number: number;
  /** What is known of it when it is not in the snapshot. */
  title?: string;
  state?: PullRequestState | null;
}) {
  const snapshot = useApp((s) => s.snapshot);
  const isPhone = useIsPhone();
  const now = useNow();
  const [open, setOpen] = useState(false);
  const pr = useMemo(
    () => allPrs(snapshot).find((p) => p.repo.toLowerCase() === repo.toLowerCase() && p.number === number),
    [snapshot, repo, number],
  );

  if (!pr) {
    return (
      <div className="dl-prline">
        <ExternalLink href={githubUrl(repo, number, "pull")}>
          <span className="mono">
            {repo}#{number}
          </span>
        </ExternalLink>
        {title && <span className="dl-prline__title">{title}</span>}
        {state && <span className="dl-prline__state">{STATE_TEXT[state]}</span>}
      </div>
    );
  }
  if (isPhone) {
    return (
      <>
        <PrCard pr={pr} now={now} showRepo focused={false} tabStop onOpen={() => setOpen(true)} onFocusRow={noRef} rowRef={noRef} />
        {open && <PhoneDetail pr={pr} now={now} onBack={() => setOpen(false)} />}
      </>
    );
  }
  return (
    <div className="dl-prrow">
      <PrRow
        pr={pr}
        now={now}
        showRepo
        expanded={open}
        focused={false}
        tabStop
        onToggle={() => setOpen((o) => !o)}
        onFocusRow={noRef}
        rowRef={noRef}
      />
    </div>
  );
}
